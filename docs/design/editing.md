# Editing

Editing is required for 1.0. The viewer came first and editing is layered on it.

- **A file opens in Files,** in its list of open files, or in a tab of its own when
  asked, with highlighting and line numbers and no wrapping. A file with unsaved edits has a dot
  after its name, and the icon of Files has one while one of its files has. Ctrl+S saves
  (Cmd+S on macOS). A file that isn't UTF-8 opens to view only, as saving it would change its bytes, and so does one
  in the [lookout](workspaces-and-runs.md#the-lookout)'s checkout while it's locked.
- **Find, in the source:** a bar over the editor, on the keys find has in a page and in
  rendered markdown, one row each in Settings, "In a page or a file": Find on Ctrl+F (Cmd+F on
  macOS), opened with the text selected or the text it had; Find next and Find previous on Ctrl+G
  and Ctrl+Shift+G (Cmd+G and Cmd+Shift+G on macOS), which work with the keys in the text too, and
  open a closed bar again. Find and replace, Ctrl+H (Cmd+Alt+F on macOS), opens it with its replace
  field; Ctrl+Shift+Enter and Ctrl+Alt+Enter replace the next match and every one. Enter,
  Shift+Enter and Esc in the bar are as in a page's. Each of its buttons has a tooltip, with its
  keys if they work from the text too: Enter and Esc, which only work in the bar, aren't named. The
  bar is the app's own, laid out as gpui-component's, whose buttons can't be given tooltips from
  outside; the editor still finds, highlights and replaces.
- **Save As:** Ctrl+Shift+S (Cmd+Shift+S on macOS) in a file, or "Save as…" in a file tab's
  menu, opens a dialog of a folder on the workspace's host and a name. The folder is listed
  through `ridged`, as the add-workspace dialog's browser lists one, so it's alike on this
  machine, an SSH host and in a container, where the system's save dialog can't see. It starts
  in the file's folder with its name written in. The crumbs and ".." go anywhere on the host, a
  folder clicked goes in, and the folder's files show dimmed, so a clash shows; a click on one
  takes its name. A name may hold folders, made if they aren't there, or be a full path. A name
  that's there turns Save into Replace, with a note saying so, and Replace writes over it as a
  save does, keeping its permissions. The file's tab, or its place in Files, becomes the
  new file, its unsaved edits and undo with it, and the old file stays as last saved; one in
  Files saved outside the worktree moves to a tab of its own.
- **Markdown:** a `.md` file opens rendered, as a page in the browser, with "Source" to see and
  edit its text. The page shows the buffer, unsaved edits included, and takes each change in
  place, so it keeps its scroll position.
  - **Rendering:** GitHub-flavored, by pulldown-cmark in the app: tables, task lists,
    strikethrough, footnotes, and headings with GitHub's ids. Code is highlighted by highlight.js
    and diagrams drawn by mermaid, both bundled in the app and written beside the page.
  - **Untrusted:** raw HTML is cleaned to an allowlist by ammonia, as GitHub does, and the page's
    content security policy runs only the app's scripts. The page shares the profile that holds
    the GitHub sign-in.
  - **Links:** a `#` link scrolls the page; a link to a file in the run opens it in Files; a web
    link opens a page tab in the run.
  - **Images:** relative ones show for workspaces on this machine. On a remote host or in a
    container only web images show, until the page can fetch through `ridged`.
  - **Find:** Ctrl+F, Find next and Find previous, the same keys as a page's and the source's,
    open the find box over the page's top right, as a page tab has it: see [Find in
    page](pages.md). It closes, with its highlights, when the tab shows Source or another file.
    It stays open while the tab is hidden, and finds again in the page made when it's shown, as a
    live reload finds again in what it shows.
  - **A hidden tab drops its page,** which is made again when shown, as the resource rules ask.
- **Images:** PNG, JPEG, GIF (animated too), WebP, BMP, TIFF, ICO and Netpbm open as a picture
  in place of the editor, drawn by GPUI from the file's bytes, which `ridged` reads, so a remote
  host or a container shows them as this machine does. An SVG opens as a picture of its buffer,
  unsaved edits included, with "Source" to see and edit its text, as markdown has.
  - **Fitted:** scaled down to fit the tab, never up, over a checkerboard where it's
    transparent. The bar gives its size in pixels and bytes.
  - **Zoom:** from 10% to 800%, 100% being its own size, scrolled both ways once it's larger
    than the tab. A picture that only fits below 10% zooms out as far as that.
    - **The bar's chip** says how large it is, `Fit · 32%` or `150%`, and opens a menu: zoom
      out and in, Fit, Actual size, 200% and 400%.
    - **Pinching** on a touchpad, and Ctrl+scroll (Cmd on macOS), zoom to anything between,
      around the point under the fingers or the pointer, which stays where it is while the
      picture has room to scroll there.
    - **Keys:** Ctrl+=, Ctrl+- and Ctrl+0, which fits it, around the middle of the tab.
    - **A click** goes between Fit and its own size, around the point clicked. Dragging does
      nothing.
    - **Kept while the tab is open,** as the file changes and while the tab is hidden, but not
      across a restart: it opens fitted.
    - **An SVG** is soft past 200%, as GPUI draws it once, at twice its size.
  - **Live:** it follows the file on disk. A read names the digest of the picture shown, and
    `ridged` sends the bytes only when they differ, so a change elsewhere in the worktree
    doesn't send the picture again. Up to 32 MiB.
  - **A hidden tab lets its decoded picture go,** decoded again when shown, scrolled where it
    was.
- **PDFs:** a PDF opens as a document in its file tab, in pdf.js, the viewer Ladybird bundles
  (Apache-2.0), with its toolbar: pages, thumbnails and outline, find and zoom. The toolbar is
  light or dark with the app; the document keeps its own colors.
  - **From a copy:** `ridged` reads the file's bytes, as it does an image's, and the app writes
    them to a file in its cache folder that only the user can read, which the viewer loads. So a
    remote host or a container shows it as this machine does. The copy goes when the tab closes,
    or at the next launch if the app was killed. Up to 32 MiB.
  - **Live:** it follows the file on disk, as an image does, and loads again on the same page,
    at the same zoom and place.
  - **To read only:** the viewer's tools for editing, Print, Save and Open are left out, with
    their keys. It works on a copy, so an edit saved there would never reach the file.
  - **Links:** one within the document moves in it; a web link opens a page tab in the run.
  - **A hidden tab drops its viewer,** made again when shown, where it was.
  - **A PDF on the web,** or one the agent opens in its page, shows in that page in the same
    viewer, as Ladybird has it, with every tool.

- **In for 1.0:** typing, undo and redo, find and replace, indentation, save, and syntax
  highlighting while editing.
- **Not in 1.0:** completion, refactoring, debugger, project-wide rename.
- **Agents edit the same files:** this is the case that makes editing here different from a
  normal editor. A clean buffer reloads silently when the file changes on disk. A buffer with
  unsaved edits never gets overwritten; the app shows that the file changed underneath and
  offers a diff against the new contents. The bar says "Changed on disk while you were
  editing", with "Show diff" (yours against the disk's), "Reload", which takes the disk's
  version as edits an undo reverses, and "Keep mine", which saves over it. Ctrl+S is refused
  until one is picked.
- **Unsaved edits outlast a quit,** as in VS Code: kept beside the state file half a second
  after typing stops, and as the app quits, with the file they were made on. Opening the tab
  again brings them back, and if the file changed meanwhile, the bar shows it.
- **Closing loses nothing unasked:** closing a file with unsaved edits asks first, and the
  dialog for closing a run or a workspace names the files whose edits would be lost.
- **A reload applies only what changed:** the app diffs the buffer against the file by lines and
  applies each changed run as an edit, rather than replacing the whole buffer. The syntax tree
  is updated rather than rebuilt, so the colors stay, and the view and cursor stay on the same
  text when lines are added above them.
- **Saves are checked:** the daemon refuses a save if the file changed since it was read, so an
  agent's work is never silently lost. A save names the digest of the bytes it is based on;
  `ridged` writes beside the file and renames over it, keeping its permissions, and through a
  link writes the file linked to. A save that finds its own text already there, as one sent
  again after a reconnect, counts as saved.
- **Language servers get harder:** with editing, hover and jump-to-definition need the buffer
  kept in sync with the server. That stays after 1.0.

## Choosing the editor component

This is an early spike, because the answer decides a large dependency and how much we build.
The aim is to reuse an existing component rather than write an editor. It must:

1. Carry an MIT, Apache-2.0 or similarly permissive license.
2. Work inside GPUI without pulling in the rest of an application.
3. Stay smooth on large files, with tree-sitter highlighting.
4. Provide undo and redo, selection, and find and replace.
5. Let us replace the buffer contents from outside, for the reload-on-change case.
6. Be actively maintained.

The choice is the code editor in gpui-component, through gpui-kit 1.0, which meets all six; see
[the second spike](history.md#the-second-spike). The fallback, had nothing fitted, was our own editor on a
rope data structure.
