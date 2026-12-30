# Waxwing's model and effort

Decisions 13 and 22 of the Waxwing plan, grouped. Both the user's, on 2026-12-29.

- **Effort is the user's to pick** (decision 13): "i think we would want to be able to pick
  effort. thats pretty normal." The default is medium ("yes a picker with medium as default").
  An automatic choice wasn't taken up.
- **The model** (decision 22): the default is per provider; with an Anthropic key it's Sonnet
  5.6, `claude-sonnet-5-6`. The user sets the model themselves, as for other agents.
- **A config file of Waxwing's own,** apart from the app's settings: the one that gives the
  key's source (see `2026-12-29-waxwing-key.md`). The CLI reads it when it runs alone, and it
  goes with Waxwing when it moves out.

Sonnet 5.6 is newer than the pinned library, whose catalog doesn't know it, so Waxwing keeps its
own table of models' limits, prices and compaction points, and runs a model the table lacks
with general limits rather than refusing it.

The first run has the model and effort in the config file; the pickers in the app are a later
run, and go onto the feature list with it.
