# Showing Waxwing's edits as they're written

Decision 19 of the Waxwing plan, the user's, on 2026-12-29.

Not in the first run. It gets a run of its own, beside the review run, since both change the
diff view. The first run routes model requests through a client layer of Waxwing's own
(`crates/waxwing/src/client.rs`), so streaming tool input (`eager_input_streaming`, and passing
the pieces on) can be added later without restructuring.
