# Find in rendered markdown

Rendered markdown has find in page, as a page tab has. The user's request. It's written into
[the design](../design/editing.md), under Markdown.

Proposed, the details, until the user decides them (pull request #16):

- The page tab and rendered markdown share one find box.
- The box works as Ladybird's own find bar does, the user's call (pull request #16): Find next and
  Find previous (Ctrl+G and Ctrl+Shift+G) work while the page has the keys, so they bring the
  highlights back after a click and open a closed box again, and Ctrl+F starts with the text
  selected in the page.
- No F3 for them, though Ladybird has it, the user's call: one key each keeps keys free, and
  Ctrl+G is the browsers' and the one the tooltips show.
- Find's keys are the same in a page, rendered markdown and the source, the user's call (pull
  request #16): one row each in Settings, in a place of their own, "In a page or a file". The
  source's find bar, gpui-component's, gives up its own Ctrl+F and Ctrl+H for them, and takes
  Find next and Find previous too. Find and replace is a file's row, on Ctrl+H (Cmd+Alt+F on
  macOS, where Ctrl+H is the editor's backspace; gpui-component had Cmd+Shift+F).
- It closes, with its highlights, on Source or another file. Left open in a tab that's hidden,
  it's still open when the tab comes back, and finds again in the page made then, from the
  first match. The user asked for that (pull request #16).
- A live reload finds again, from the first match, as Ladybird's find starts over.
- A PDF has none of it: pdf.js's own find is on Ctrl+F there, and finds in every page, where
  Ladybird's finds only in the pages pdf.js has laid out text for (3 matches against pdf.js's 5
  in a 4-page test PDF).
