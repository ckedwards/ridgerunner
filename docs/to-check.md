# To check by hand

What's been built but couldn't be checked without a person at the machine: things to hear,
or keys and clicks that tests stood in for. Check an item off when it's tried, and say what
was wrong, if anything.

## Getting your attention

- [ ] **The needs-you sound:** two rising plucked notes, when a run off screen needs you. Is
      it clear without being harsh?
- [ ] **The done sound:** one softer note, when a run off screen finishes.
- [ ] **No sound for the run on screen,** with the window in front.
- [ ] **`"sounds": false`** in the state file silences both.
- [ ] **A notification** when a run needs you and the window is behind; none when it's in
      front, and none for a run that finishes.
- [ ] **Ctrl+Shift+J** goes to the oldest run that needs you, with its agent focused. A test
      trigger stood in for the key.
- [ ] **Clicking "N need you ›"** does the same.

## Settings

Opened by a test hack; the keys and clicks are untried.

- [ ] **Ctrl+,** and the gear open the dialog; ↑↓ move, ←→ and Space change, Esc closes.
- [ ] **Theme:** Light and Dark apply at once; System follows the desktop again.
- [ ] **Scrollback:** a new shell after a change keeps that many lines.
- [ ] **New containers get:** the new-run dialog's second page starts from them.

## Restoring after a restart

- [ ] **A real reboot:** after a conversation with an agent, restart the machine and open the
      app. The run shown resumes the conversation; the others resume when first opened. Tested
      by stopping `ridged`, with a stand-in transcript.
- [ ] **After `/clear`**, a restart resumes the new conversation, not the one before it.
- [ ] **A run that finished and was looked at** shows no green dot after the app is opened
      again.
- [ ] **The agent starts under fish**, if fish is the login shell on some host. Untested: fish
      isn't installed here.

## Editing

Tested with a hack that typed and saved for the test, so the keys themselves are untried.

- [ ] **Typing, undo and redo, selection with the mouse,** and input methods if you use any.
- [ ] **Ctrl+S** saves, and the tab's dot goes.
- [ ] **Find and replace:** Ctrl+F, then Ctrl+Shift+Enter replaces the next match and
      Ctrl+Alt+Enter replaces all.
- [ ] **An agent edits a file you're editing:** the bar shows; "Show diff", "Reload" (then an
      undo brings your edits back) and "Keep mine" each do what they say.
- [ ] **Closing a tab with unsaved edits** asks; closing its run names the file.
- [ ] **Quitting with unsaved edits,** by closing the window: they're back on reopening.
      Tested by killing the app after the half-second pause, not by closing it.

## Files and markdown

- [ ] **A double click** on a file in the changes view opens it in a tab; a click on a deleted
      file's ghost does nothing. A test trigger stood in for the click.
- [ ] **"Open ›"** over a diff opens the file.
- [ ] **"Source" and "Rendered"** switch a markdown tab between its text and its rendering.
- [ ] **Bold in a markdown quote** looked no heavier than the text around it.
