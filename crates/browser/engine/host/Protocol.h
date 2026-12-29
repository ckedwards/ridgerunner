/*
 * The messages between zgx and its Ladybird host, over one stream socket. The Rust side
 * (zgx-desktop's native_host/ladybird/protocol.rs) is the reference: keep the two in step.
 *
 * A message is a little-endian u32 length (of what follows), a u8 kind and its fields: integers and floats as
 * themselves, strings as a u32 byte count and UTF-8. A message that carries file descriptors (Store) sends them with
 * its first byte (SCM_RIGHTS); the reader queues descriptors as they arrive and each such message takes its own.
 */

#pragma once

#include <AK/ByteBuffer.h>
#include <AK/ByteString.h>
#include <AK/Optional.h>
#include <AK/String.h>
#include <AK/Types.h>
#include <AK/Vector.h>

namespace ZgxHost {

enum class ToHost : u8 {
    CreateView = 1,
    CloseView = 2,
    LoadUrl = 3,
    LoadHtml = 4,
    Reload = 5,
    Stop = 6,
    Traverse = 7,
    Resize = 8,
    Mouse = 9,
    Wheel = 10,
    Key = 11,
    Focus = 12,
    Done = 13,
    Zoom = 14,
    RunScript = 15,
    ImeMark = 16,
    ImeCommit = 17,
    ImeUnmark = 18,
    Visible = 19,
    Snapshot = 20,
    ReloadIgnoringCache = 21,
    Edit = 22,
    ClipboardData = 23,
    // Added for Ridgerunner's browser spike: the answers to Ladybird's passkey prompts (`ToZgx::PasskeyChoice`, `Pin`,
    // `SecurityKeyPrompt`).
    PasskeyChoice = 24,
    Pin = 25,
    SecurityKeyCancel = 26,
    // Added for Ridgerunner: the color scheme pages are told the app is in (`prefers-color-scheme`), for every view:
    // 0 the system's, 1 light, 2 dark. The view id is ignored.
    ColorScheme = 27,
    // Added for Ridgerunner: a script, an expression, to evaluate in the page, with a request id, for the agent to read
    // the run's pages: answered by `ToZgx::Evaluated`.
    Evaluate = 28,
    // Added for Ridgerunner: find in page, through Ladybird's own: a u8 for what, 0 a query (a u8, 1 to match case,
    // then the text), 1 the next match, 2 the one before, 3 done. Answered by `ToZgx::Found`.
    Find = 29,
    // Added for Ridgerunner: mute or unmute the view's sound, through Ladybird's own per-tab mute: a u8, 1 to mute.
    // The page goes on playing and isn't told; the AudioServer leaves it out of the mix.
    Mute = 30,
    // Added for Ridgerunner: cookies for the jar every view uses, as a site's server would set them, for a cookie
    // handoff: a u32 count, then for each the URL it's set from and its `Set-Cookie` line. The view id is ignored.
    SetCookies = 31,
    // Added for Ridgerunner: one cookie's value, by a request id, the URL a request would carry it to and its name:
    // answered by `ToZgx::Cookie`. The view id is ignored.
    GetCookie = 32,
    // Added for Ridgerunner: show the view's page's source in its place, as a new entry in its history, whose address
    // (`ToZgx::Url`) is `view-source:` and the page's, and whose title is the page's.
    Source = 33,
    // Added for Ridgerunner: whether the app takes what the view's page logs to its console: a u8, 1 to. What the page
    // logged before is sent first, then each message as it comes (`ToZgx::Console`), of each page it goes on to load.
    Console = 34,
    // Added for Ridgerunner: closes the page's `alert`, `confirm` or `prompt` (`ToZgx::Dialog`): a u8, 1 for OK, 0 for
    // Cancel. Nothing if none is open.
    DialogAnswer = 35,
};

enum class ToZgx : u8 {
    Ready = 101,
    Store = 102,
    Present = 103,
    Title = 104,
    Url = 105,
    Loading = 106,
    LoadFinished = 107,
    History = 108,
    Cursor = 109,
    // A window the page opened: its address, then a u8, 1 for a pop-up that could talk to the page (`Popup`, main.cpp).
    NewWindow = 110,
    Crashed = 111,
    Editing = 112,
    LinkHovered = 113,
    ThemeColor = 114,
    Snapshot = 115,
    ClipboardWrite = 116,
    ClipboardRead = 117,
    Favicon = 118,
    // Added for Ridgerunner's browser spike: Ladybird's passkey prompts, which the embedder draws.
    PasskeyChoice = 119,
    Pin = 120,
    SecurityKeyPrompt = 121,
    PasskeyMessage = 122,
    PasskeyDismiss = 123,
    // Added for Ridgerunner: an `Evaluate`'s answer, by its request id: whether the script gave a string, and the
    // string, or what it gave instead or threw.
    Evaluated = 124,
    // Added for Ridgerunner: where a find is: the current match's index from 0, and whether the count is known, then
    // the count.
    Found = 125,
    // Added for Ridgerunner: backing stores of the view's that Ladybird let go of for good, which the app drops: a u32
    // count, then each one's id. A store sent later under one of those ids is a new one.
    Retire = 126,
    // Added for Ridgerunner: whether the view is playing sound, muted or not, by Ladybird's "playing audio" tab
    // indicator, which lingers a few seconds after the sound stops: a u8, 1 while it plays.
    Audible = 127,
    // Added for Ridgerunner: the page opened a window that has no address for the app to show, as one a script fills. It
    // can still be given one, which `NewWindow` then tells.
    WindowUnshown = 128,
    // Added for Ridgerunner: a top-level navigation began, with the address it was asked for, before any redirect.
    LoadStart = 129,
    // Added for Ridgerunner: a `GetCookie`'s answer, with view 0: the request id, whether the jar has the cookie,
    // and its value.
    Cookie = 130,
    // Added for Ridgerunner: a download of the page's was refused, as pages can't download: its address, or nothing where
    // that alone wouldn't get it again, as with a blob: URL or the answer to a form.
    DownloadRefused = 131,
    // Added for Ridgerunner: a right click in the page that the page didn't take for itself, for the app to show its menu:
    // where, as two i32s, in the view's device pixels.
    ContextMenu = 132,
    // Added for Ridgerunner: what the page logged to its console, while the app takes it (`ToHost::Console`): the level,
    // and the values logged, a JSON array of them as Ladybird describes them to developer tools.
    Console = 134,
    // Added for Ridgerunner: the page waits on a dialog: a u8, 0 an `alert`, 1 a `confirm`, 2 a `prompt`, and its text.
    // Its script goes on once the app answers (`ToHost::DialogAnswer`).
    Dialog = 135,
};

class Writer {
public:
    explicit Writer(ToZgx kind)
    {
        m_bytes.append(0);
        m_bytes.append(0);
        m_bytes.append(0);
        m_bytes.append(0);
        m_bytes.append(static_cast<u8>(kind));
    }

    template<typename T>
    Writer& raw(T value)
    {
        u8 bytes[sizeof(T)];
        __builtin_memcpy(bytes, &value, sizeof(T));
        for (auto byte : bytes)
            m_bytes.append(byte);
        return *this;
    }
    Writer& u8_(u8 value) { return raw(value); }
    Writer& u32_(u32 value) { return raw(value); }
    Writer& i32_(i32 value) { return raw(value); }
    Writer& u64_(u64 value) { return raw(value); }
    Writer& f64_(double value) { return raw(value); }
    Writer& bytes(ReadonlyBytes value)
    {
        raw(static_cast<u32>(value.size()));
        for (auto byte : value)
            m_bytes.append(byte);
        return *this;
    }
    Writer& str(StringView value)
    {
        raw(static_cast<u32>(value.length()));
        for (auto c : value)
            m_bytes.append(static_cast<u8>(c));
        return *this;
    }

    Vector<u8> const& finish()
    {
        u32 length = m_bytes.size() - 4;
        __builtin_memcpy(m_bytes.data(), &length, 4);
        return m_bytes;
    }

private:
    Vector<u8> m_bytes;
};

class Reader {
public:
    Reader(ReadonlyBytes bytes)
        : m_bytes(bytes)
    {
    }

    template<typename T>
    T raw()
    {
        T value {};
        if (m_offset + sizeof(T) > m_bytes.size()) {
            m_failed = true;
            return value;
        }
        __builtin_memcpy(&value, m_bytes.data() + m_offset, sizeof(T));
        m_offset += sizeof(T);
        return value;
    }
    u8 u8_() { return raw<u8>(); }
    u32 u32_() { return raw<u32>(); }
    i32 i32_() { return raw<i32>(); }
    u64 u64_() { return raw<u64>(); }
    double f64_() { return raw<double>(); }
    ByteString str()
    {
        auto length = u32_();
        if (m_failed || m_offset + length > m_bytes.size()) {
            m_failed = true;
            return {};
        }
        ByteString value { reinterpret_cast<char const*>(m_bytes.data() + m_offset), length };
        m_offset += length;
        return value;
    }
    bool failed() const { return m_failed; }

private:
    ReadonlyBytes m_bytes;
    size_t m_offset { 0 };
    bool m_failed { false };
};

}
