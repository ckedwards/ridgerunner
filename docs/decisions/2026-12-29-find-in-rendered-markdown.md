# Find in rendered markdown

Rendered markdown has find in page, as a page tab has. The user's request. It's written into
[the design](../design/editing.md), under Markdown.

Proposed, the details, until the user decides them (pull request #16):

- The page tab and rendered markdown share one find box.
- It has its own row in Settings, "Find in rendered markdown" on Ctrl+F in a file, so Ctrl+F in
  the source stays the editor's find bar.
- It closes, with its highlights, on Source or another file. Left open in a tab that's hidden,
  it's still open when the tab comes back, and finds again in the page made then, from the
  first match. The user asked for that (pull request #16).
- A live reload finds again, from the first match, as Ladybird's find starts over.
- A PDF has none of it: pdf.js's own find is on Ctrl+F there, and finds in every page, where
  Ladybird's finds only in the pages pdf.js has laid out text for (3 matches against pdf.js's 5
  in a 4-page test PDF).
