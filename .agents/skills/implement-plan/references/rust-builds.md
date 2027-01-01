# Build Rust projects

## Use the existing target folder

Respect `$CARGO_TARGET_DIR`. If it's set, or the project's rules name a target folder, build there, even from a temporary checkout or crate, because a second one takes up a lot of disk space.

Use a separate folder only if the builds still conflict badly after cleaning as below, such as WASM plugins from two versions overwriting each other while both are needed. Delete it afterwards.

## Clean when switching checkouts

Two checkouts of one project can get mixed up in a shared folder. Cargo goes by timestamps, so it may take one checkout's build as up to date for the other, and silently run the wrong code.

To prevent that, run this in the checkout you're about to build, each time you switch:

```bash
cargo clean --workspace
```

Run it once more when you're done, while the temporary checkout still exists, so that the user's next build is really theirs.

It removes the project's own crates and keeps the compiled dependencies. It covers only debug builds for this machine, so repeat it with the flags you built with, such as `--release` or `--target wasm32-wasip1`, and in each workspace you built.

There's nothing to clean if you only build in the user's own checkout and no other checkout of the project shares the folder. Building only in a temporary one still counts as a switch, because the user's next build comes after it.
