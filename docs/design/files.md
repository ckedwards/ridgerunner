# Files

Files is the run's worktree: every file, and the files open.

- **The tree** has every file, the changed ones badged as in [Changes](changes.md), by the comparison
  chosen there: added, modified and renamed. A deleted file is only in Changes. When the
  comparison can't be made, as when the branch shares no history with its base, the tree still
  has every file, with no badges and no marks in the gutter.
- **Each file has its type's icon** before its name, in the tree and in Changes' list: the
  language's or format's logo, as VS Code draws them, from Material Icon Theme (MIT), in their own
  colors. A type with none of its own has an outline file. A folder has its ▸ or ▾ in the same
  place, so names line up. About 70 common types have one, matched by the whole name first
  (`Cargo.lock`, `Dockerfile`, `README.md`) and then the extension (`crates/app/src/file_icon.rs`).
- **The shown file** is always itself, a changed one with its changed lines marked in the editor's
  gutter: added, changed, and where lines went, in the badges' colors. "Diff" over a modified or
  renamed one goes to Changes, on that file.
- **Beside each other:** the tree is on the left, with the files open in a short list under it, and
  the shown file on the right. Each part's header folds it. The edges between the tree and the shown file,
  and between the tree and the open files, are dragged to resize them. Up and Down go through the
  files the tree shows.
- **The open files:** one click shows a file and puts it in the list in italics, until the next
  click replaces it; a double click, or an edit, keeps it, and a double click puts the cursor in
  it. A file closes from its × or a middle click. A right click on a file offers to keep it, to
  close it, or to open it in a tab of its own on the Bench, the one way a file of the worktree gets a tab. There is no second
  row of tabs for open files: the window has enough rows.
- **A new file,** but in the locked [lookout](workspaces-and-runs.md#the-lookout): the "+" at the end of the tree's header opens a
  field at the top of the tree for a path from the worktree's root, with the shown file's folder
  written in and selected, so typing replaces it and → types after it. New file… in a folder's
  right-click menu, a file's (its folder) or the tree's empty space's (the root) opens the field
  first in that folder, for a path from there. A path such as `docs/notes.md` makes the folders
  it needs. The line under the field says what Enter makes, or refuses a name that leaves the
  worktree, names a folder, or names a file or folder the tree knows is there; `ridged` makes a
  file only where there's none, so one the tree hasn't listed is refused too. Enter makes the
  empty file on the workspace's host and opens it, kept, with the cursor in it; Esc drops the
  field.
- **Sticky lines,** as in VS Code: as a file scrolls, the first line of each scope the top is
  inside (a function, a block, an element) stays pinned over it, up to five, outermost first,
  from the editor's own fold ranges; a scope opened by a brace on a line of its own is pinned
  by the line above it, which says what it is. When a scope's last line comes up, its pinned line rides
  up ahead of it and slides away under the one over it, smoothly, as VS Code's do. A click on
  one scrolls to it. A diff pins the line of the hunk the top is in, which carries git's
  context: the function or heading it's in; the next hunk's line pushes it out.
- **The tree lives in `ridged`:** it builds the tree and keeps it. The app gets the mode's
  changed paths, with each folder's count, and a folder's children as it opens. Linux's whole
  file list is 3.9 MB, too much to send on every refresh; a typical branch's changes are a couple
  of kilobytes.
- **On the workspace's host,** even for a run in a container: the worktree is the same folder,
  and git on the host reaches it as quickly.
