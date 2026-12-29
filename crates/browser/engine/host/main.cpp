/*
 * zgx's Ladybird host: runs Ladybird's LibWebView for one zgx app, which talks to it over the socket it passes
 * (--zgx-socket <fd>) in the messages of Protocol.h. Each of the app's web views is a view here; the frames Ladybird's
 * Compositor presents go to the app as the shared buffers they are in (their descriptors once, then which one shows
 * what), and nothing is sent while a page is idle.
 */

#include "Protocol.h"

#include <AK/HashMap.h>
#include <AK/HashTable.h>
#include <AK/LexicalPath.h>
#include <AK/OwnPtr.h>
#include <AK/ScopeGuard.h>
#include <LibCore/AnonymousBuffer.h>
#include <LibCore/ArgsParser.h>
#include <LibCore/EventLoop.h>
#include <LibCore/Notifier.h>
#include <LibCore/System.h>
#include <LibCore/Timer.h>
#include <LibGfx/Bitmap.h>
#include <LibGfx/Cursor.h>
#include <LibGfx/SharedImageBuffer.h>
#include <LibGfx/SystemTheme.h>
#include <LibHTTP/Cookie/ParsedCookie.h>
#include <LibMain/Main.h>
#include <LibURL/Parser.h>
#include <LibWebCommon/WebView/Debugger.h>
#include <LibWebCommon/Page/InputEvent.h>
#include <LibWebCommon/WebView/Utilities.h>
#include <LibWebView/Application.h>
#include <LibWebView/CanonicalBrowsingContext.h>
#include <LibWebView/CanonicalNavigation.h>
#include <LibWebView/CanonicalTraversable.h>
#include <LibWebView/BrowsingSession.h>
#include <LibWebView/ContextMenuRequest.h>
#include <LibWebView/CookieJar.h>
#include <LibWebView/FetchController.h>
#include <LibWebView/HeadlessWebView.h>
#include <LibWebView/NavigationLoader.h>
#include <LibWebView/PageBackingStores.h>
#include <LibWebView/URL.h>
#include <LibWebCommon/Clipboard/SystemClipboard.h>
#include <LibWebView/WebContentPage.h>

#include <errno.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <unistd.h>

namespace ZgxHost {

class Connection;
static Connection* s_connection;

class Connection {
public:
    explicit Connection(int fd)
        : m_fd(fd)
    {
        m_notifier = Core::Notifier::construct(fd, Core::Notifier::Type::Read);
        m_notifier->on_activation = [this] { read_available(); };
    }

    Function<void(ToHost, Reader&)> on_message;
    Function<void()> on_closed;

    void send(Writer& writer, Optional<int> fd = {})
    {
        auto const& bytes = writer.finish();
        size_t sent = 0;
        while (sent < bytes.size()) {
            struct iovec iov { const_cast<u8*>(bytes.data() + sent), bytes.size() - sent };
            struct msghdr message {};
            message.msg_iov = &iov;
            message.msg_iovlen = 1;
            alignas(struct cmsghdr) char control[CMSG_SPACE(sizeof(int))] {};
            if (sent == 0 && fd.has_value()) {
                message.msg_control = control;
                message.msg_controllen = sizeof(control);
                auto* header = CMSG_FIRSTHDR(&message);
                header->cmsg_level = SOL_SOCKET;
                header->cmsg_type = SCM_RIGHTS;
                header->cmsg_len = CMSG_LEN(sizeof(int));
                __builtin_memcpy(CMSG_DATA(header), &*fd, sizeof(int));
            }
            auto n = ::sendmsg(m_fd, &message, 0);
            if (n < 0) {
                if (errno == EINTR)
                    continue;
                // The app is gone: nothing more to show anything to.
                if (on_closed)
                    on_closed();
                return;
            }
            sent += n;
        }
    }

private:
    void read_available()
    {
        u8 buffer[64 * 1024];
        auto n = ::read(m_fd, buffer, sizeof(buffer));
        if (n <= 0) {
            if (n < 0 && (errno == EINTR || errno == EAGAIN))
                return;
            m_notifier->set_enabled(false);
            if (on_closed)
                on_closed();
            return;
        }
        m_pending.append(buffer, n);
        size_t offset = 0;
        while (m_pending.size() - offset >= 5) {
            u32 length;
            __builtin_memcpy(&length, m_pending.data() + offset, 4);
            if (m_pending.size() - offset - 4 < length)
                break;
            auto kind = static_cast<ToHost>(m_pending[offset + 4]);
            Reader reader { ReadonlyBytes { m_pending.data() + offset + 5, length - 1 } };
            if (on_message)
                on_message(kind, reader);
            offset += 4 + length;
        }
        m_pending.remove(0, offset);
    }

    int m_fd { -1 };
    RefPtr<Core::Notifier> m_notifier;
    Vector<u8> m_pending;
};

// How often a view looks for backing stores Ladybird let go of (`View::retire_gone_stores`).
static constexpr auto RETIREMENT_CHECK_INTERVAL = AK::Duration::from_milliseconds(2000);

// What a backing store's buffer is known by, which outlives its id and its address: ids start again in a new WebContent
// process, and a new buffer is often allocated where a freed one was. On Linux it's the inode of the buffer's file,
// which isn't reused; on macOS, the IOSurface's id.
static Optional<u64> buffer_identity(Gfx::SharedImageBuffer const& buffer)
{
#if defined(AK_OS_MACOS)
    return static_cast<u64>(buffer.iosurface_handle().id());
#else
    auto bitmap = buffer.bitmap_if_present();
    if (!bitmap || !bitmap->anonymous_buffer().is_valid())
        return {};
    struct stat file;
    if (fstat(bitmap->anonymous_buffer().fd(), &file) < 0)
        return {};
    return file.st_ino;
#endif
}

// Pages can't download: Ladybird saves a page's download in the user's downloads folder and tells the embedder nothing,
// so the host refuses each one as Ladybird asks where to save it (`Application::default_path_for_downloaded_file`), and
// tells the app (`ToZgx::DownloadRefused`). Ladybird then reports the refusal with the download's URL
// (`Application::display_error_dialog`), but not whose it was, which is worked out here.
class Downloads {
public:
    // Ladybird's message for one refused, around its URL.
    static constexpr auto MESSAGE = "Unable to download "sv;
#define DOWNLOAD_REFUSED "refused by Ridgerunner"
    static constexpr auto MESSAGE_END = ": " DOWNLOAD_REFUSED ""sv;

    // `on_refused` is given the URL of a download of the view's, or nothing where the URL alone wouldn't get it again.
    static void add(WebView::ViewImplementation const& view, Function<void(StringView)> on_refused)
    {
        s_on_refused.set(view.view_id(), move(on_refused));
    }
    static void remove(WebView::ViewImplementation const& view) { s_on_refused.remove(view.view_id()); }

    // The user, or the agent, pressed a button or a key in the view.
    static void pressed_in(WebView::ViewImplementation const& view) { s_last_pressed = view.view_id(); }

    // The page handled an input event. A link with a `download` attribute is fetched apart from any page, but its fetch
    // is there by now if the event started it.
    static void handled_input(WebView::ViewImplementation const& view)
    {
        auto const& pending = view.session().pending_download_fetches;
        s_fetches.remove_all_matching([&](u64 fetch, u64) { return !pending.contains(fetch); });
        for (auto const& [fetch, _] : pending) {
            if (!s_fetches.contains(fetch))
                s_fetches.set(fetch, view.view_id());
        }
    }

    static void refused(StringView url)
    {
        bool sent_a_form = false;
        auto view = navigating_to(url, sent_a_form);
        if (!view.has_value())
            view = fetching();
        if (!view.has_value())
            view = s_last_pressed;
        if (!view.has_value() || !s_on_refused.contains(*view)) {
            // One no input started, in a view nothing was pressed in: only sure when there's one view.
            if (s_on_refused.size() != 1)
                return;
            view = s_on_refused.begin()->key;
        }
        // Not a blob: or data: URL, which is the page's own, nor one that answered a form's POST.
        auto fetchable = !sent_a_form && (url.starts_with("http://"sv) || url.starts_with("https://"sv));
        s_on_refused.get(*view).value()(fetchable ? url : ""sv);
    }

private:
    // The view with a navigation, in it or a frame of its, whose response came from `url`.
    static Optional<u64> navigating_to(StringView url, bool& sent_a_form)
    {
        Optional<u64> found;
        WebView::ViewImplementation::for_each_view([&](WebView::ViewImplementation& view) {
            if (!view.has_traversable() || !s_on_refused.contains(view.view_id()))
                return IterationDecision::Continue;
            view.traversable().for_each_in_inclusive_subtree([&](WebView::CanonicalNavigable& navigable) {
                auto navigation = navigable.uncommitted_navigation();
                auto const* loading = navigation ? navigation->state.get_pointer<WebView::CanonicalNavigation::Populating>() : nullptr;
                // Still waiting for its response.
                if (!loading || loading->loader->navigation_params_creation())
                    return IterationDecision::Continue;
                // It has a response's URL only where redirects changed it.
                auto const& entry = loading->loader->request().history_entry;
                auto response_url = loading->loader->response_url().value_or(entry.url);
                if (response_url.serialize(URL::ExcludeFragment::Yes) != url.find_first_split_view('#'))
                    return IterationDecision::Continue;
                sent_a_form = entry.document_state.resource.has<Web::HTML::POSTResource>();
                found = view.view_id();
                return IterationDecision::Break;
            });
            return found.has_value() ? IterationDecision::Break : IterationDecision::Continue;
        });
        return found;
    }

    // The view whose input started the fetch that just ended: Ladybird lets go of it as it handles its response.
    static Optional<u64> fetching()
    {
        auto const& pending = WebView::Application::default_session().pending_download_fetches;
        for (auto const& [fetch, view] : s_fetches) {
            if (!pending.contains(fetch)) {
                auto found = view;
                s_fetches.remove(fetch);
                return found;
            }
        }
        return {};
    }

    static inline HashMap<u64, Function<void(StringView)>> s_on_refused;
    // The fetches of links with a `download` attribute, by Ladybird's number for each, and the view each is from.
    static inline HashMap<u64, u64> s_fetches;
    static inline Optional<u64> s_last_pressed;
};

static void send_download_refused(u64 view, StringView url)
{
    Writer writer { ToZgx::DownloadRefused };
    writer.u64_(view).str(url);
    s_connection->send(writer);
}

// How long a window a page opened waits for an address before it closes.
static constexpr auto NEW_WINDOW_WAIT = AK::Duration::from_seconds(30);
// How long before the app is told it has none, which it is as long as a script only writes in it. Told late rather than
// wrongly: many scripts write "Loading" and then load a page.
static constexpr auto NEW_WINDOW_UNSHOWN = AK::Duration::from_seconds(3);

// Whether a window was asked for as a pop-up, by its size or `popup`, with its opener in reach, as sign-ins that report
// back to the page do. In a tab of its own it can't. A plain new tab often keeps its opener too, but seldom uses it.
enum class Popup : bool {
    No,
    Yes,
};

// A window a page opened, which the app shows as a tab of its own, by its address. Ladybird makes the window before the
// page says what to load in it, so it waits here, unseen and muted, for its first address, tells the app that
// (`ToZgx::NewWindow`) and closes. Its opener owns it (`adopt_child_web_view`), and frees it once it closes.
class NewWindow final : public WebView::HeadlessWebView {
public:
    // `traversable` is what the page opened; none for a link the user opens in a new tab, which Ladybird then loads here.
    static ErrorOr<NonnullOwnPtr<NewWindow>> create(u64 opener, Core::AnonymousBuffer theme, Web::DevicePixelSize size, Popup popup = Popup::No, Optional<WebView::CanonicalTraversable&> traversable = {})
    {
        auto window = adopt_own(*new NewWindow(opener, move(theme), size, popup));
        TRY(window->initialize_tab(Web::HTML::VisibilityState::Hidden, traversable));
        window->set_page_mute_state(Web::HTML::MuteState::Muted);
        // A form sent to a new window can lead to a download, which leaves the window with no page to show.
        Downloads::add(*window, [window = window.ptr()](StringView url) {
            send_download_refused(window->m_opener, url);
            window->m_wait->start(AK::Duration::zero());
        });
        return window;
    }

    virtual ~NewWindow() override { Downloads::remove(*this); }

private:
    NewWindow(u64 opener, Core::AnonymousBuffer theme, Web::DevicePixelSize size, Popup popup)
        : WebView::HeadlessWebView(move(theme), size)
        , m_opener(opener)
        , m_popup(popup)
    {
        // A load starts as its request does, and closing takes the request back, so the tab's is the only one.
        add_navigation_listener({
            .on_load_start = [this](URL::URL const& url) { load_started(url); },
            .on_load_finish = [this](URL::URL const& url) { load_finished(url); },
        });
        m_unshown = Core::Timer::create_single_shot(NEW_WINDOW_UNSHOWN, [this] {
            Writer writer { ToZgx::WindowUnshown };
            writer.u64_(m_opener);
            s_connection->send(writer);
        });
        m_unshown->start();
        m_wait = Core::Timer::create_single_shot(NEW_WINDOW_WAIT, [this] { close(); });
        m_wait->start();
    }

    void load_started(URL::URL const& url)
    {
        // The blank page a window starts with, and a script run in it: its address is still to come.
        if (url.scheme().is_one_of("about"sv, "javascript"sv))
            return;
        m_unshown->stop();
        // A form's submission can't be sent again from its address, so it goes through here, and the app shows the page
        // it leads to.
        if (auto navigation = traversable().uncommitted_navigation()) {
            auto const* loading = navigation->state.get_pointer<WebView::CanonicalNavigation::Populating>();
            if (loading && loading->loader->request().history_entry.document_state.resource.has<Web::HTML::POSTResource>()) {
                m_submitting = true;
                m_wait->stop();
                return;
            }
        }
        show(url);
    }

    void load_finished(URL::URL const& url)
    {
        if (!m_submitting || m_closing)
            return;
        // Still blank: the submission led to no page, as a download does, or this is the blank page's own load.
        if (url.scheme() == "about"sv)
            m_wait->start();
        else
            show(url);
    }

    void show(URL::URL const& url)
    {
        if (m_closing)
            return;
        // Another program's, such as a mailto: link, has no page to show.
        if (WebView::is_url_handled_internally(url)) {
            auto text = url.serialize();
            Writer writer { ToZgx::NewWindow };
            writer.u64_(m_opener).str(text.bytes_as_string_view()).u8_(m_popup == Popup::Yes ? 1 : 0);
            s_connection->send(writer);
        }
        close();
    }

    void close()
    {
        m_closing = true;
        if (on_close)
            on_close();
    }

    u64 m_opener { 0 };
    Popup m_popup { Popup::No };
    bool m_submitting { false };
    bool m_closing { false };
    RefPtr<Core::Timer> m_unshown;
    RefPtr<Core::Timer> m_wait;
};

// One of the app's web views.
// A console message: its level, and what was logged as a JSON array, each value as Ladybird describes it to developer
// tools, which the app writes out.
struct ConsoleMessage {
    StringView level;
    String values;
};

// None for what logs nothing, as the end of a group.
static Optional<ConsoleMessage> console_message(WebView::ConsoleOutput const& output)
{
    auto level_name = [](WebView::ConsoleLogLevel level) {
        switch (level) {
        case WebView::ConsoleLogLevel::Assert:
        case WebView::ConsoleLogLevel::Error:
            return "error"sv;
        case WebView::ConsoleLogLevel::Warn:
            return "warn"sv;
        case WebView::ConsoleLogLevel::Debug:
            return "debug"sv;
        case WebView::ConsoleLogLevel::Info:
            return "info"sv;
        default:
            return "log"sv;
        }
    };
    auto text = [](StringView level, StringBuilder& builder) -> Optional<ConsoleMessage> {
        JsonArray values;
        values.must_append(MUST(builder.to_string()));
        return ConsoleMessage { level, values.serialized() };
    };
    return output.output.visit(
        [&](WebView::ConsoleLog const& log) -> Optional<ConsoleMessage> {
            JsonArray values;
            for (auto const& argument : log.arguments)
                values.must_append(argument);
            return ConsoleMessage { level_name(log.level), values.serialized() };
        },
        [&](WebView::ConsoleError const& error) -> Optional<ConsoleMessage> {
            StringBuilder builder;
            if (error.inside_promise)
                builder.append("Unhandled rejection: "sv);
            if (!error.name.is_empty())
                builder.appendff("{}: ", error.name);
            builder.append(error.message);
            if (!error.trace.is_empty()) {
                auto const& at = error.trace.first();
                if (at.file.has_value() && at.line.has_value())
                    builder.appendff(" ({}:{})", *at.file, *at.line);
            }
            return text("error"sv, builder);
        },
        [&](WebView::ConsoleTrace const& trace) -> Optional<ConsoleMessage> {
            StringBuilder builder;
            builder.appendff("Trace: {}", trace.label);
            return text("log"sv, builder);
        },
        [](WebView::ConsoleGroupEnd const&) -> Optional<ConsoleMessage> { return {}; });
}

class View final : public WebView::HeadlessWebView {
public:
    static NonnullOwnPtr<View> create(u64 id, Core::AnonymousBuffer theme, Web::DevicePixelSize size, double device_pixel_ratio)
    {
        auto view = adopt_own(*new View(id, move(theme), size));
        view->m_device_pixel_ratio = device_pixel_ratio;
        MUST(view->initialize_tab(Web::HTML::VisibilityState::Visible));
        Downloads::add(*view, [id](StringView url) { send_download_refused(id, url); });
#if !defined(AK_OS_MACOS)
        // Frames in shared memory, which the app maps and uploads what changed of: a GPU's buffers would need
        // importing into the app's device, which comes later.
        view->set_presents_from_cpu_memory(true);
#endif
        auto* checked = view.ptr();
        view->m_retirement_check = Core::Timer::create_repeating(RETIREMENT_CHECK_INTERVAL, [checked] { checked->retire_gone_stores(); });
        view->m_retirement_check->start();
        return view;
    }

    virtual ~View() override { Downloads::remove(*this); }

    void resize(Web::DevicePixelSize size, double device_pixel_ratio)
    {
        m_device_pixel_ratio = device_pixel_ratio;
        reset_viewport_size(size);
        handle_resize();
    }

    // An editing command from the app: 0 copy, 1 cut, 2 paste, 3 select all, 4 undo, 5 redo. Copy and cut put the
    // selection on the app's clipboard; paste reads it (the Application's clipboard hooks, below).
    void edit(u8 command)
    {
        auto to_clipboard = [](ByteString const& text) -> ErrorOr<void> {
            WebView::Application::the().set_clipboard_text(MUST(String::from_byte_string(text)));
            return {};
        };
        switch (command) {
        case 0:
            selected_text()->when_resolved(to_clipboard);
            break;
        case 1:
            cut_selection();
            break;
        case 2:
            paste_from_clipboard(Web::Clipboard::PasteMode::AllMimeTypes);
            break;
        case 3:
            select_all();
            break;
        case 4:
            undo();
            break;
        case 5:
            redo();
            break;
        default:
            break;
        }
    }

    // The whole document's pixels, painted by WebContent for this, to the app as a shared buffer (`ToZgx::Snapshot`).
    // One at a time, as Ladybird takes them; a request while one is out is answered at once without one.
    void snapshot(u64 request)
    {
        if (m_snapshot_request.has_value()) {
            send_snapshot(request, nullptr);
            return;
        }
        m_snapshot_request = request;
        request_screenshot_of_page();
    }

    // A script evaluated as the console would, its answer to the app as `ToZgx::Evaluated`: for the agent to read the
    // run's pages.
    void evaluate(u64 request, String const& script)
    {
        // Ladybird answers with what the script gave and nothing to tell which script it was, and not at all if it
        // threw. So the script, an expression, says its request itself, whether it gave a string, and the string or
        // what went wrong.
        js_console_input(MUST(String::formatted(R"~~~((() => {{
    try {{
        const given = (
{}
);
        return typeof given === "string" ? "{}:1:" + given : "{}:0:" + typeof given;
    }} catch (error) {{
        return "{}:0:" + (error instanceof Error ? `${{error.name}}: ${{error.message}}` : "an error");
    }}
}})())~~~",
            script, request, request, request)));
    }

    // What the page logs, to the app as `ToZgx::Console`, through what Ladybird sends its developer tools: first what
    // it logged before, which Ladybird keeps, then the rest as it comes. Ladybird asks each page the view goes on to
    // load for the same.
    void take_console(bool take)
    {
        if (!take) {
            on_console_message = {};
            did_disconnect_devtools_client();
            return;
        }
        on_console_message = [this](WebView::ConsoleOutput output) {
            auto message = console_message(output);
            if (!message.has_value())
                return;
            Writer writer { ToZgx::Console };
            writer.u64_(m_id).str(message->level).str(message->values.bytes_as_string_view());
            s_connection->send(writer);
        };
        start_sending_console_output(true, true);
    }

    // Closes the page's dialog, if one is open.
    void answer_dialog(bool accept)
    {
        if (m_pending_dialog == Web::PendingDialog::None)
            return;
        if (accept)
            on_request_accept_dialog();
        else
            on_request_dismiss_dialog();
    }

    // Shows the page's source in its place, as a new entry in its history (`ToHost::Source`).
    void ask_source()
    {
        if (shown_source())
            return;
        m_source_asked = url();
        // Not `get_source`: with the source shown in the page's own view, Ladybird takes the page for its source once the
        // user goes back to it, and gives none.
        page().async_get_source();
    }

    // The tab Ladybird asks for to show the source in, once for each time the app asked: this one, unless it has gone to
    // another page since.
    Optional<WebView::ViewImplementation&> tab_for_source()
    {
        auto asked = exchange(m_source_asked, {});
        if (!asked.has_value() || *asked != url())
            return {};
        m_source_to_come = PageSource { asked->serialize(), title() };
        return *this;
    }

    // Find in page, through Ladybird's: a query, the next or previous match, or done (`ToHost::Find`).
    void find(u8 what, bool match_case, ByteString const& query)
    {
        switch (what) {
        case 0:
            find_in_page(Utf16String::from_utf8(MUST(String::from_byte_string(query))),
                match_case ? CaseSensitivity::CaseSensitive : CaseSensitivity::CaseInsensitive);
            break;
        case 1:
            find_in_page_next_match();
            break;
        case 2:
            find_in_page_previous_match();
            break;
        case 3:
            find_in_page_end();
            break;
        default:
            break;
        }
    }

    // The app is done reading the frame it was last sent, up to `bitmap_id`'s: every backing store Ladybird let go
    // of before it may be painted into again.
    void done(i32 bitmap_id)
    {
        if (bitmap_id != m_last_sent_bitmap)
            return;
        for (auto id : m_held_releases)
            WebView::HeadlessWebView::release_backing_store(id);
        m_held_releases.clear();
    }

    // Tells the app which of the backing stores it was sent Ladybird let go of for good, so it can unmap them, and forgets
    // them, so a store sent later under the same id is sent anew. Ladybird retires stores on its own timers (a burst's
    // spares, a hidden page's), and replaces them all on a resize or a new WebContent process, and tells the embedder
    // none of it: so the host looks, before each frame and every few seconds, for stores whose buffer is none of those
    // the view still holds.
    void retire_gone_stores()
    {
        if (m_sent_buffers.is_empty())
            return;
        HashTable<u64> held;
        for (auto const* buffer : backing_stores().shared_image_buffers()) {
            if (auto identity = buffer_identity(*buffer); identity.has_value())
                held.set(*identity);
        }
        Vector<i32> gone;
        for (auto const& [id, identity] : m_sent_buffers) {
            if (!held.contains(identity))
                gone.append(id);
        }
        if (gone.is_empty())
            return;
        Writer retire { ToZgx::Retire };
        retire.u64_(m_id).u32_(gone.size());
        for (auto id : gone) {
            retire.i32_(id);
            m_sent_buffers.remove(id);
#if defined(AK_OS_MACOS)
            // The host's own copy of the store, which the app was sent.
            m_copies.remove(id);
            m_pending_damage.remove(id);
#endif
        }
        s_connection->send(retire);
    }

private:
    View(u64 id, Core::AnonymousBuffer theme, Web::DevicePixelSize size)
        : WebView::HeadlessWebView(move(theme), size)
        , m_id(id)
    {
        on_title_change = [this](Utf16String const& title) {
            auto const* source = shown_source();
            auto text = (source ? source->page_title : title).to_utf8();
            Writer writer { ToZgx::Title };
            writer.u64_(m_id).str(text.bytes_as_string_view());
            s_connection->send(writer);
        };
        on_url_change = [this](URL::URL const& url) {
            auto text = address(url);
            Writer writer { ToZgx::Url };
            writer.u64_(m_id).str(text.bytes_as_string_view());
            s_connection->send(writer);
            send_history();
        };
        on_loading_state_change = [this](bool loading) {
            Writer writer { ToZgx::Loading };
            writer.u64_(m_id).u8_(loading ? 1 : 0);
            s_connection->send(writer);
        };
        // The address each top-level navigation was asked for, before its redirects: the page a sign-in was for.
        add_navigation_listener({
            .on_load_start = [this](URL::URL const& url) {
                auto text = url.serialize();
                Writer writer { ToZgx::LoadStart };
                writer.u64_(m_id).str(text.bytes_as_string_view());
                s_connection->send(writer);
            },
            .on_load_finish = {},
        });
        on_load_finish = [this](URL::URL const& url) {
            auto text = address(url);
            Writer writer { ToZgx::LoadFinished };
            writer.u64_(m_id).str(text.bytes_as_string_view());
            s_connection->send(writer);
            send_history();
        };
        on_link_hover = [this](URL::URL const& url) {
            auto text = url.serialize();
            Writer writer { ToZgx::LinkHovered };
            writer.u64_(m_id).str(text.bytes_as_string_view());
            s_connection->send(writer);
        };
        on_link_unhover = [this] {
            Writer writer { ToZgx::LinkHovered };
            writer.u64_(m_id).str(""sv);
            s_connection->send(writer);
        };
        // A page without a theme color reports a transparent one.
        on_theme_color_change = [this](Gfx::Color color) {
            Writer writer { ToZgx::ThemeColor };
            writer.u64_(m_id).u8_(color.alpha() > 0 ? 1 : 0).u8_(color.red()).u8_(color.green()).u8_(color.blue()).u8_(color.alpha());
            s_connection->send(writer);
        };
        // Why WebContent ended: 0 crashed, 1 out of memory, 2 killed (it broke the IPC protocol).
        on_web_content_crashed = [this](WebContentCrashReason reason) {
            u8 why = 0;
            if (reason == WebContentCrashReason::ExceededMemoryLimit)
                why = 1;
            else if (reason == WebContentCrashReason::RejectedIPC)
                why = 2;
            Writer writer { ToZgx::Crashed };
            writer.u64_(m_id).u8_(why);
            s_connection->send(writer);
        };
        // The page's icon, its pixels inline (icons are small); none when it has none.
        // Ladybird's passkey prompts, drawn by the app (added for Ridgerunner's browser spike). Each question has a
        // request id that its answer names; a dismissal takes away the questions that are open, unanswered.
        on_request_passkey_choice = [this](WebView::PasskeyChoiceKind kind, String const& rp_id, Vector<Utf16String> const& options, WebView::PasskeyChoiceCallback callback) {
            auto request = ++m_next_passkey_request;
            m_passkey_choices.set(request, move(callback));
            Writer writer { ToZgx::PasskeyChoice };
            writer.u64_(m_id).u64_(request).u8_(static_cast<u8>(kind)).str(rp_id).u32_(options.size());
            for (auto const& option : options)
                writer.str(option.to_utf8());
            s_connection->send(writer);
        };
        on_request_pin = [this](WebView::PinPromptReason reason, String const& rp_id, Function<void(Optional<String>)> on_pin) {
            auto request = ++m_next_passkey_request;
            m_pin_requests.set(request, move(on_pin));
            Writer writer { ToZgx::Pin };
            writer.u64_(m_id).u64_(request).u8_(static_cast<u8>(reason)).str(rp_id);
            s_connection->send(writer);
        };
        on_request_security_key_prompt = [this](WebView::SecurityKeyPromptKind kind, String const& rp_id, ReadonlyBytes, Function<void()> on_cancel) {
            auto request = ++m_next_passkey_request;
            m_security_key_cancels.set(request, move(on_cancel));
            Writer writer { ToZgx::SecurityKeyPrompt };
            writer.u64_(m_id).u64_(request).u8_(static_cast<u8>(kind)).str(rp_id);
            s_connection->send(writer);
        };
        on_show_passkey_message = [this](WebView::PasskeyMessage message, String const& rp_id) {
            Writer writer { ToZgx::PasskeyMessage };
            writer.u64_(m_id).u8_(static_cast<u8>(message)).str(rp_id);
            s_connection->send(writer);
        };
        on_dismiss_passkey_prompt = [this] {
            m_passkey_choices.clear();
            m_pin_requests.clear();
            m_security_key_cancels.clear();
            Writer writer { ToZgx::PasskeyDismiss };
            writer.u64_(m_id);
            s_connection->send(writer);
        };
        on_favicon_change = [this](Optional<Gfx::Bitmap const&> favicon, Optional<URL::URL const&>) {
            Writer writer { ToZgx::Favicon };
            writer.u64_(m_id);
            if (!favicon.has_value()) {
                writer.u8_(0);
            } else {
                auto const& bitmap = *favicon;
                writer.u8_(1)
                    .u32_(bitmap.width())
                    .u32_(bitmap.height())
                    .u32_(bitmap.pitch())
                    .u8_(static_cast<u8>(bitmap.format()))
                    .u8_(bitmap.alpha_type() == Gfx::AlphaType::Premultiplied ? 1 : 0)
                    .bytes({ bitmap.scanline_u8(0), bitmap.size_in_bytes() });
            }
            s_connection->send(writer);
        };
        on_find_in_page = [this](size_t current, Optional<size_t> const& total) {
            Writer writer { ToZgx::Found };
            writer.u64_(m_id).u64_(current).u8_(total.has_value() ? 1 : 0).u64_(total.value_or(0));
            s_connection->send(writer);
        };
        on_received_js_console_result = [this](WebView::DebuggerValue result) {
            if (result.type != WebView::DebuggerValueType::String)
                return;
            // The request, whether it gave a string, and the rest, as `evaluate` has the script say them.
            auto answer = result.text.to_utf8();
            auto text = answer.bytes_as_string_view();
            auto colon = text.find(':');
            if (!colon.has_value() || text.length() < *colon + 3)
                return;
            auto request = text.substring_view(0, *colon).to_number<u64>();
            if (!request.has_value())
                return;
            Writer writer { ToZgx::Evaluated };
            writer.u64_(m_id).u64_(*request);
            writer.u8_(text[*colon + 1] == '1' ? 1 : 0).str(text.substring_view(*colon + 3));
            s_connection->send(writer);
        };
        // The page's dialogs: Ladybird's headless view keeps which is open, and the app is told to answer it.
        on_request_alert = [this, keep = move(on_request_alert)](auto const& message) {
            keep(message);
            send_dialog(0, message);
        };
        on_request_confirm = [this, keep = move(on_request_confirm)](auto const& message) {
            keep(message);
            send_dialog(1, message);
        };
        on_request_prompt = [this, keep = move(on_request_prompt)](auto const& message, auto const& text) {
            keep(message, text);
            send_dialog(2, message);
        };
        on_tab_indicator_change = [this](WebView::TabIndicator indicator, bool visible) {
            if (indicator != WebView::TabIndicator::PlayingAudio)
                return;
            Writer writer { ToZgx::Audible };
            writer.u64_(m_id).u8_(visible ? 1 : 0);
            s_connection->send(writer);
        };
        on_cursor_change = [this](Gfx::Cursor const& cursor) {
            u8 standard = 0;
            if (auto const* named = cursor.get_pointer<Gfx::StandardCursor>())
                standard = static_cast<u8>(*named);
            Writer writer { ToZgx::Cursor };
            writer.u64_(m_id).u8_(standard);
            s_connection->send(writer);
        };
        on_finish_handling_mouse_event = [this](Web::MouseEvent const&, Web::EventResult) { Downloads::handled_input(*this); };
        on_finish_handling_key_event = [this](Web::KeyEvent const&) { Downloads::handled_input(*this); };
        on_new_web_view = [this](auto, Web::HTML::WebViewHints const& hints, WebView::CanonicalTraversable& traversable) -> String {
            auto has_opener = traversable.active_browsing_context().opener_browsing_context() != nullptr;
            auto popup = hints.popup && has_opener ? Popup::Yes : Popup::No;
            auto window = NewWindow::create(m_id, m_theme, m_viewport_size, popup, traversable);
            if (window.is_error())
                return {};
            return adopt_child_web_view(window.release_value()).handle();
        };
    }

    void send_dialog(u8 kind, Utf16String const& message)
    {
        auto text = message.to_utf8();
        Writer writer { ToZgx::Dialog };
        writer.u64_(m_id).u8_(kind).str(text.bytes_as_string_view());
        s_connection->send(writer);
    }

    // A link the user opens in a new tab, with a middle click or Ctrl held.
    virtual WebView::ViewImplementation* create_view_for_new_tab_or_window(WebView::IsPrivate) override
    {
        auto window = NewWindow::create(m_id, m_theme, m_viewport_size);
        if (window.is_error())
            return nullptr;
        return &adopt_child_web_view(window.release_value());
    }

    // A right click the page left to the browser: one that cancels its `contextmenu` event never gets here.
    virtual void did_request_context_menu(WebView::ContextMenuRequest request) override
    {
        Writer writer { ToZgx::ContextMenu };
        writer.u64_(m_id).i32_(request.widget_position.x()).i32_(request.widget_position.y());
        s_connection->send(writer);
    }

    void send_snapshot(u64 request, Gfx::Bitmap const* bitmap)
    {
        Writer writer { ToZgx::Snapshot };
        writer.u64_(m_id).u64_(request);
        if (!bitmap || !bitmap->anonymous_buffer().is_valid()) {
            writer.u8_(0);
            s_connection->send(writer);
            return;
        }
        auto const& buffer = bitmap->anonymous_buffer();
        writer.u8_(1)
            .u32_(bitmap->width())
            .u32_(bitmap->height())
            .u32_(bitmap->pitch())
            .u8_(static_cast<u8>(bitmap->format()))
            .u8_(bitmap->alpha_type() == Gfx::AlphaType::Premultiplied ? 1 : 0)
            .u64_(buffer.size());
        s_connection->send(writer, buffer.fd());
    }

    // The host asks for no screenshots of Ladybird's own (they save files), so one it didn't ask for is dropped.
    virtual void did_receive_screenshot(Badge<WebView::ViewImplementation>, Gfx::ShareableBitmap const& screenshot) override
    {
        if (!m_snapshot_request.has_value())
            return;
        auto request = m_snapshot_request.release_value();
        send_snapshot(request, screenshot.is_valid() ? screenshot.bitmap() : nullptr);
    }

    // The page whose source is shown.
    struct PageSource {
        String page_url;
        Utf16String page_title;
    };

    // The source the page now shown is, if it is one. Ladybird calls every source about:srcdoc, so they're told apart by
    // the document of their history entry, which going back and forward keeps: the active entry's, as the history's
    // current one is still the page before while the address and title change.
    PageSource const* shown_source()
    {
        auto const& entry = traversable().active_session_history_entry();
        if (!entry || !entry->url.equals(URL::about_srcdoc(), URL::ExcludeFragment::Yes))
            return nullptr;
        auto document = entry->document_state->id;
        if (!m_sources.contains(document) && m_source_to_come.has_value())
            m_sources.set(document, m_source_to_come.release_value());
        auto source = m_sources.find(document);
        return source == m_sources.end() ? nullptr : &source->value;
    }

    // The address of the page now shown, for the app: a source's as browsers write it.
    String address(URL::URL const& url)
    {
        if (auto const* source = shown_source())
            return MUST(String::formatted("view-source:{}", source->page_url));
        return url.serialize();
    }

    void send_history()
    {
        Writer writer { ToZgx::History };
        writer.u64_(m_id).u8_(can_navigate_back() ? 1 : 0).u8_(can_navigate_forward() ? 1 : 0);
        s_connection->send(writer);
    }

    virtual void did_change_session_history(WebView::SessionHistorySnapshot const&, URL::URL const&) override { send_history(); }

    virtual void did_accept_presented_backing_store(i32 bitmap_id, Gfx::IntRect damage) override
    {
        // Stores replaced since the last frame go first, so the app has dropped them before one under a reused id comes.
        retire_gone_stores();
        auto frame = backing_stores().displayed_frame();
        if (!frame.has_value() || !frame->shared_image_buffer)
            return;
        auto identity = buffer_identity(*frame->shared_image_buffer);
        if (!identity.has_value())
            return;
#if !defined(AK_OS_MACOS)
        auto bitmap = frame->shared_image_buffer->bitmap_if_present();
        if (!bitmap)
            return;
        auto& buffer = bitmap->anonymous_buffer();
        // A backing store is sent once, and again when its buffer changes, as a resize or a new WebContent process
        // makes new ones (`buffer_identity`).
        auto sent = m_sent_buffers.get(bitmap_id);
        if (!sent.has_value() || *sent != *identity) {
            Writer store { ToZgx::Store };
            store.u64_(m_id)
                .i32_(bitmap_id)
                .u32_(bitmap->width())
                .u32_(bitmap->height())
                .u32_(bitmap->pitch())
                .u8_(static_cast<u8>(bitmap->format()))
                .u8_(bitmap->alpha_type() == Gfx::AlphaType::Premultiplied ? 1 : 0)
                .u64_(buffer.size());
            s_connection->send(store, buffer.fd());
            m_sent_buffers.set(bitmap_id, *identity);
        }
#endif
#if defined(AK_OS_MACOS)
        // Here the Compositor's stores are IOSurfaces, which reach another process as Mach ports. Until the app imports
        // them, each store has a shared buffer of the host's that what changed of each frame is copied into.
        auto bitmap = frame->shared_image_buffer->bitmap_if_present();
        if (!bitmap)
            return;
        auto size = static_cast<size_t>(bitmap->pitch()) * bitmap->height();
        auto copy = m_copies.get(bitmap_id);
        bool fresh = !copy.has_value() || copy->size() != size || m_sent_buffers.get(bitmap_id) != identity;
        if (fresh) {
            auto buffer = Core::AnonymousBuffer::create_with_size(size);
            if (buffer.is_error())
                return;
            m_copies.set(bitmap_id, buffer.release_value());
            copy = m_copies.get(bitmap_id);
            Writer store { ToZgx::Store };
            store.u64_(m_id)
                .i32_(bitmap_id)
                .u32_(bitmap->width())
                .u32_(bitmap->height())
                .u32_(bitmap->pitch())
                .u8_(static_cast<u8>(bitmap->format()))
                .u8_(bitmap->alpha_type() == Gfx::AlphaType::Premultiplied ? 1 : 0)
                .u64_(size);
            s_connection->send(store, copy->fd());
            m_sent_buffers.set(bitmap_id, *identity);
        }
        // The rows this store missed: what changed since it last showed a frame, which is everything a newer frame in
        // another store changed too. Copying the whole damage of the frames since keeps it simple: the union of what
        // the stores' frames changed since this one was filled.
        auto rect = fresh ? bitmap->rect() : m_pending_damage.get(bitmap_id).value_or(bitmap->rect()).united(damage).intersected(bitmap->rect());
        // Every other store now lacks this frame's change.
        for (auto& [id, pending] : m_pending_damage) {
            if (id != bitmap_id)
                pending = pending.united(damage);
        }
        for (auto& [id, _] : m_copies) {
            if (id != bitmap_id && !m_pending_damage.contains(id))
                m_pending_damage.set(id, damage);
        }
        // The Compositor announces a frame once its GPU work is scheduled, not once it's done. Reading the surface on
        // the CPU needs it locked, which also waits for those GPU writes: without the lock, the copy can catch the frame
        // half-drawn and keep it until that part changes again. A frame that can't be locked isn't shown, and what it
        // would have copied stays pending for this store's next one.
        auto const& surface = frame->shared_image_buffer->iosurface_handle();
        if (!surface.lock_read_only()) {
            m_pending_damage.set(bitmap_id, rect);
            return;
        }
        {
            ScopeGuard unlock_surface = [&] { surface.unlock_read_only(); };
            auto const* source = reinterpret_cast<u8 const*>(bitmap->scanline_u8(0));
            auto* target = copy->data<u8>();
            for (int y = rect.top(); y < rect.bottom(); ++y)
                __builtin_memcpy(target + y * bitmap->pitch() + rect.left() * 4, source + y * bitmap->pitch() + rect.left() * 4, rect.width() * 4);
        }
        m_pending_damage.remove(bitmap_id);
#endif
        m_last_sent_bitmap = bitmap_id;
        Writer present { ToZgx::Present };
        present.u64_(m_id)
            .i32_(bitmap_id)
            .i32_(damage.x())
            .i32_(damage.y())
            .i32_(damage.width())
            .i32_(damage.height())
            .u32_(frame->size.width())
            .u32_(frame->size.height())
            .f64_(frame->device_pixel_ratio);
        s_connection->send(present);
    }

    // A paste reads the app's clipboard (the Application's, below), not the copy LibWebView keeps.
    virtual void read_clipboard_item(Function<void(Web::Clipboard::SystemClipboardItem)> on_read) const override
    {
        WebView::Application::the().read_clipboard_item(move(on_read));
    }

    // Held until the app is done with the frames before (`done`).
    virtual void release_backing_store(i32 bitmap_id) override
    {
        if (bitmap_id < 0)
            return;
        m_held_releases.append(bitmap_id);
    }

public:
    void answer_passkey_choice(u64 request, i32 index)
    {
        if (auto callback = m_passkey_choices.take(request); callback.has_value())
            (*callback)(index < 0 ? Optional<u32> {} : Optional<u32> { static_cast<u32>(index) });
    }
    void answer_pin(u64 request, Optional<String> pin)
    {
        if (auto callback = m_pin_requests.take(request); callback.has_value())
            (*callback)(move(pin));
    }
    void cancel_security_key(u64 request)
    {
        if (auto callback = m_security_key_cancels.take(request); callback.has_value())
            (*callback)();
    }

private:
    u64 m_next_passkey_request { 0 };
    HashMap<u64, WebView::PasskeyChoiceCallback> m_passkey_choices;
    HashMap<u64, Function<void(Optional<String>)>> m_pin_requests;
    HashMap<u64, Function<void()>> m_security_key_cancels;

    u64 m_id { 0 };
    // Each backing store sent to the app, by id: its buffer as last sent (`buffer_identity`).
    HashMap<i32, u64> m_sent_buffers;
    RefPtr<Core::Timer> m_retirement_check;
#if defined(AK_OS_MACOS)
    HashMap<i32, Core::AnonymousBuffer> m_copies;
    HashMap<i32, Gfx::IntRect> m_pending_damage;
#endif
    Vector<i32> m_held_releases;
    i32 m_last_sent_bitmap { -1 };
    Optional<u64> m_snapshot_request;
    // The page whose source the app asked for, until Ladybird has it; then the source, until its page is shown; and each
    // one in the history, by its entry's document.
    Optional<URL::URL> m_source_asked;
    Optional<PageSource> m_source_to_come;
    HashMap<Web::HTML::CrossProcessId, PageSource> m_sources;
};

class Application final : public WebView::Application {
    WEB_VIEW_APPLICATION(Application)

public:
    Application()
        : WebView::Application(OptionalNone {})
    {
    }

    int socket_fd { -1 };

    virtual void create_platform_arguments(Core::ArgsParser& args_parser) override
    {
        args_parser.add_option(socket_fd, "The socket to the zgx app", "zgx-socket", 0, "fd");
    }

    virtual bool should_coordinate_browser_process() const override { return false; }

    // Only for a page's source, which Ladybird would show in a new tab: it's shown in the page's own, so Back returns to
    // the page. Ladybird opens no other tab of its own here.
    virtual Optional<WebView::ViewImplementation&> open_blank_new_tab(Web::HTML::ActivateTab, WebView::ViewImplementation const* source_view, MayBePrivate) const override
    {
        auto* view = dynamic_cast<View*>(const_cast<WebView::ViewImplementation*>(source_view));
        if (!view)
            return {};
        return view->tab_for_source();
    }

    // Where a page's download would be saved: nowhere (`Downloads`).
    virtual ErrorOr<LexicalPath> default_path_for_downloaded_file(ByteString const&) const override
    {
        return Error::from_string_literal(DOWNLOAD_REFUSED);
    }
    virtual void display_error_dialog(StringView message) const override
    {
        if (message.starts_with(Downloads::MESSAGE) && message.ends_with(Downloads::MESSAGE_END)) {
            Downloads::refused(message.substring_view(Downloads::MESSAGE.length(), message.length() - Downloads::MESSAGE.length() - Downloads::MESSAGE_END.length()));
            return;
        }
        WebView::Application::display_error_dialog(message);
    }

    // The clipboard is the app's: what pages copy goes to it, and pastes read it (`ToZgx::ClipboardWrite`, `ClipboardRead`,
    // answered by `ToHost::ClipboardData`).
    virtual void insert_clipboard_item(Web::Clipboard::SystemClipboardItem item) override
    {
        ByteString text, html;
        for (auto const& representation : item.system_clipboard_representations) {
            auto const* data = representation.data.get_pointer<ByteString>();
            if (!data)
                continue;
            if (representation.name == "text/plain"sv)
                text = *data;
            else if (representation.name == "text/html"sv)
                html = *data;
        }
        WebView::Application::insert_clipboard_item(move(item));
        Writer writer { ToZgx::ClipboardWrite };
        writer.u64_(0).str(text).str(html);
        if (s_connection)
            s_connection->send(writer);
    }
    virtual void set_clipboard_text(String text, ClipboardType type) override
    {
        WebView::Application::set_clipboard_text(text, type);
        Writer writer { ToZgx::ClipboardWrite };
        writer.u64_(0).str(text.bytes_as_string_view()).str(""sv);
        if (s_connection)
            s_connection->send(writer);
    }
    virtual void read_clipboard_item(Function<void(Web::Clipboard::SystemClipboardItem)> on_read) const override
    {
        auto request = ++m_next_clipboard_read;
        m_clipboard_reads.set(request, move(on_read));
        Writer writer { ToZgx::ClipboardRead };
        writer.u64_(0).u64_(request);
        if (s_connection)
            s_connection->send(writer);
    }
    virtual void read_clipboard_text(ClipboardType, Function<void(Utf16String)> on_read) const override
    {
        read_clipboard_item([on_read = move(on_read)](Web::Clipboard::SystemClipboardItem item) {
            for (auto const& representation : item.system_clipboard_representations) {
                if (representation.name == "text/plain"sv) {
                    if (auto const* data = representation.data.get_pointer<ByteString>()) {
                        on_read(Utf16String::from_utf8(*data));
                        return;
                    }
                }
            }
            on_read({});
        });
    }
    void answer_clipboard(u64 request, ByteString text, ByteString html)
    {
        auto on_read = m_clipboard_reads.take(request);
        if (!on_read.has_value())
            return;
        Web::Clipboard::SystemClipboardItem item;
        if (!text.is_empty())
            item.system_clipboard_representations.append({ .name = "text/plain"_string, .data = move(text) });
        if (!html.is_empty())
            item.system_clipboard_representations.append({ .name = "text/html"_string, .data = move(html) });
        (*on_read)(move(item));
    }

    mutable u64 m_next_clipboard_read { 0 };
    mutable HashMap<u64, Function<void(Web::Clipboard::SystemClipboardItem)>> m_clipboard_reads;
    virtual bool should_use_os_geolocation() const override { return false; }
};

static Web::UIEvents::KeyModifier modifiers_from(u8 bits)
{
    return static_cast<Web::UIEvents::KeyModifier>(bits & Web::UIEvents::Mod_Mask);
}

class Host {
public:
    Host(Connection& connection, Core::AnonymousBuffer theme)
        : m_connection(connection)
        , m_theme(move(theme))
    {
        m_connection.on_message = [this](ToHost kind, Reader& reader) { handle(kind, reader); };
        m_connection.on_closed = [] { Core::EventLoop::current().quit(0); };
        Writer ready { ToZgx::Ready };
        m_connection.send(ready);
    }

private:
    View* view(u64 id)
    {
        auto it = m_views.find(id);
        return it == m_views.end() ? nullptr : it->value.ptr();
    }

    void handle(ToHost kind, Reader& reader)
    {
        auto id = reader.u64_();
        if (kind == ToHost::ClipboardData) {
            auto request = reader.u64_();
            auto text = reader.str();
            auto html = reader.str();
            if (!reader.failed())
                static_cast<Application&>(WebView::Application::the()).answer_clipboard(request, move(text), move(html));
            return;
        }
        if (kind == ToHost::ColorScheme) {
            auto scheme = reader.u8_();
            if (reader.failed() || scheme > 2)
                return;
            // Through Ladybird's settings, which apply it to every view and to each page a view goes on to host.
            auto appearance = WebView::Application::settings().appearance();
            appearance.website_color_scheme = static_cast<WebView::ThemePreference>(scheme);
            WebView::Application::settings().set_appearance(appearance);
            return;
        }
        if (kind == ToHost::SetCookies) {
            set_cookies(reader);
            return;
        }
        if (kind == ToHost::GetCookie) {
            auto request = reader.u64_();
            auto text = reader.str();
            auto name = reader.str();
            if (reader.failed())
                return;
            Optional<HTTP::Cookie::Cookie> cookie;
            if (auto url = URL::Parser::basic_parse(text); url.has_value())
                cookie = WebView::Application::default_session().cookie_jar->get_named_cookie(*url, name);
            Writer writer { ToZgx::Cookie };
            writer.u64_(0).u64_(request).u8_(cookie.has_value() ? 1 : 0);
            writer.str(cookie.has_value() ? cookie->value.bytes_as_string_view() : ""sv);
            m_connection.send(writer);
            return;
        }
        if (kind == ToHost::CreateView) {
            auto width = reader.u32_();
            auto height = reader.u32_();
            auto dpr = reader.f64_();
            if (reader.failed() || m_views.contains(id))
                return;
            m_views.set(id, View::create(id, m_theme, { width, height }, dpr));
            return;
        }
        auto* target = view(id);
        if (!target)
            return;
        switch (kind) {
        case ToHost::CloseView:
            m_views.remove(id);
            break;
        case ToHost::LoadUrl: {
            auto text = reader.str();
            if (auto url = URL::Parser::basic_parse(text); url.has_value())
                target->load_from_browser_ui(*url);
            break;
        }
        case ToHost::LoadHtml:
            target->load_html(reader.str());
            break;
        case ToHost::Reload:
            target->reload();
            break;
        case ToHost::Stop:
            target->stop_loading();
            break;
        case ToHost::Traverse:
            target->traverse_the_history_by_delta(reader.i32_());
            break;
        case ToHost::Resize: {
            auto width = reader.u32_();
            auto height = reader.u32_();
            auto dpr = reader.f64_();
            if (!reader.failed())
                target->resize({ width, height }, dpr);
            break;
        }
        case ToHost::Mouse: {
            Web::MouseEvent event {};
            event.type = static_cast<Web::MouseEvent::Type>(reader.u8_());
            auto x = reader.f64_();
            auto y = reader.f64_();
            event.position = { x, y };
            event.screen_position = event.position;
            event.button = static_cast<Web::UIEvents::MouseButton>(reader.u8_());
            event.buttons = static_cast<Web::UIEvents::MouseButton>(reader.u8_());
            event.modifiers = modifiers_from(reader.u8_());
            event.click_count = reader.u8_();
            if (event.type == Web::MouseEvent::Type::MouseDown)
                Downloads::pressed_in(*target);
            if (!reader.failed())
                target->enqueue_input_event(move(event));
            break;
        }
        case ToHost::Wheel: {
            Web::MouseEvent event {};
            event.type = Web::MouseEvent::Type::MouseWheel;
            auto x = reader.f64_();
            auto y = reader.f64_();
            event.position = { x, y };
            event.screen_position = event.position;
            event.wheel_delta_x = reader.f64_();
            event.wheel_delta_y = reader.f64_();
            event.wheel_delta_precision = reader.u8_() ? Web::WheelDeltaPrecision::Precise : Web::WheelDeltaPrecision::Discrete;
            event.modifiers = modifiers_from(reader.u8_());
            event.wheel_tick_120ths_x = Web::wheel_tick_120ths_from_pixel_delta(event.wheel_delta_x, event.wheel_delta_precision);
            event.wheel_tick_120ths_y = Web::wheel_tick_120ths_from_pixel_delta(event.wheel_delta_y, event.wheel_delta_precision);
            if (!reader.failed())
                target->enqueue_input_event(move(event));
            break;
        }
        case ToHost::Key: {
            Web::KeyEvent event {};
            event.type = static_cast<Web::KeyEvent::Type>(reader.u8_());
            event.key = static_cast<Web::UIEvents::KeyCode>(reader.u32_());
            event.modifiers = modifiers_from(reader.u8_());
            event.code_point = reader.u32_();
            event.repeat = reader.u8_() != 0;
            Downloads::pressed_in(*target);
            event.should_insert_text = event.type == Web::KeyEvent::Type::KeyDown && event.code_point != 0;
            if (!reader.failed())
                target->enqueue_input_event(move(event));
            break;
        }
        case ToHost::Focus:
            target->set_has_system_focus(reader.u8_() != 0);
            break;
        case ToHost::Done:
            target->done(reader.i32_());
            break;
        case ToHost::Zoom:
            target->set_zoom(reader.f64_());
            break;
        case ToHost::RunScript:
            target->run_javascript(MUST(String::from_byte_string(reader.str())));
            break;
        case ToHost::ImeMark:
            target->set_marked_text_from_input_method(Utf16String::from_utf8(MUST(String::from_byte_string(reader.str()))));
            break;
        case ToHost::ImeCommit:
            target->commit_text_from_input_method(Utf16String::from_utf8(MUST(String::from_byte_string(reader.str()))));
            break;
        case ToHost::ImeUnmark:
            target->unmark_text_from_input_method();
            break;
        case ToHost::ReloadIgnoringCache:
            target->reload(WebView::BypassCache::Yes);
            break;
        case ToHost::Edit:
            target->edit(reader.u8_());
            break;
        case ToHost::Snapshot:
            target->snapshot(reader.u64_());
            break;
        case ToHost::Find: {
            auto what = reader.u8_();
            auto match_case = what == 0 ? reader.u8_() : 0;
            auto query = what == 0 ? reader.str() : ByteString {};
            if (!reader.failed())
                target->find(what, match_case != 0, query);
            break;
        }
        case ToHost::Evaluate: {
            auto request = reader.u64_();
            auto script = reader.str();
            if (!reader.failed())
                target->evaluate(request, MUST(String::from_byte_string(script)));
            break;
        }
        case ToHost::Source:
            target->ask_source();
            break;
        case ToHost::Console:
            target->take_console(reader.u8_() != 0);
            break;
        case ToHost::DialogAnswer:
            target->answer_dialog(reader.u8_() != 0);
            break;
        case ToHost::Visible:
            target->set_system_visibility_state(reader.u8_() ? Web::HTML::VisibilityState::Visible : Web::HTML::VisibilityState::Hidden);
            break;
        case ToHost::Mute:
            target->set_page_mute_state(reader.u8_() ? Web::HTML::MuteState::Muted : Web::HTML::MuteState::Unmuted);
            break;
        case ToHost::PasskeyChoice: {
            auto request = reader.u64_();
            auto index = reader.i32_();
            if (!reader.failed())
                target->answer_passkey_choice(request, index);
            break;
        }
        case ToHost::Pin: {
            auto request = reader.u64_();
            auto given = reader.u8_();
            auto pin = reader.str();
            if (!reader.failed())
                target->answer_pin(request, given ? Optional<String> { MUST(String::from_byte_string(pin)) } : Optional<String> {});
            break;
        }
        case ToHost::SecurityKeyCancel: {
            auto request = reader.u64_();
            if (!reader.failed())
                target->cancel_security_key(request);
            break;
        }
        default:
            break;
        }
    }

    // A cookie handoff's cookies, into the jar every view uses, as from a response: HttpOnly and `__Host-` ones are
    // allowed from there. Ladybird keeps them in its profile's database on its own timer.
    static void set_cookies(Reader& reader)
    {
        auto count = reader.u32_();
        auto& jar = *WebView::Application::default_session().cookie_jar;
        for (u32 i = 0; i < count && !reader.failed(); ++i) {
            auto text = reader.str();
            auto line = reader.str();
            if (reader.failed())
                return;
            auto url = URL::Parser::basic_parse(text);
            if (!url.has_value())
                continue;
            if (auto cookie = HTTP::Cookie::parse_cookie(*url, line); cookie.has_value())
                jar.set_cookie(*url, *cookie, HTTP::Cookie::Source::Http, {}, HTTP::Cookie::SameSiteContext::same_site());
        }
    }

    Connection& m_connection;
    Core::AnonymousBuffer m_theme;
    HashMap<u64, NonnullOwnPtr<View>> m_views;
};

}

ErrorOr<int> ladybird_main(Main::Arguments arguments)
{
    auto app = TRY(ZgxHost::Application::create(arguments));
    if (app->socket_fd < 0) {
        warnln("zgx-ladybird-host runs under a zgx app, which passes --zgx-socket");
        return 1;
    }
    auto theme_path = LexicalPath::join(WebView::s_ladybird_resource_root, "themes"sv, "Default.ini"sv);
    auto theme = TRY(Gfx::load_system_theme(theme_path.string()));

    ZgxHost::Connection connection { app->socket_fd };
    ZgxHost::s_connection = &connection;
    ZgxHost::Host host { connection, move(theme) };
    return app->execute();
}
