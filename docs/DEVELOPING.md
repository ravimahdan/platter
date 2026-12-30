# Working on Platter

How the code is laid out is in [ARCHITECTURE.md](ARCHITECTURE.md). How to propose a change is in [CONTRIBUTING.md](../CONTRIBUTING.md).

## Set up

You need Rust 1.95 or later from [rustup](https://rustup.rs) and a C compiler (`gcc` or `clang`). No other library is needed to build: X11, Wayland and OpenGL are loaded when the program starts. [BUILDING.md](../BUILDING.md) has the commands for each distribution.

If the build complains about an old Rust version, another toolkit's `rustc` comes first on your `PATH`. Run `export PATH="$HOME/.cargo/bin:$PATH"` first.

## Build and run

| Command | What for |
|---|---|
| `cargo run --profile quick` | trying things out: nearly as fast as the release, and quick to build |
| `cargo build --release` | the real thing, one to two minutes |
| `make help` | everything else, such as tests, checks and packages |

## Debug

| Setting | Effect |
|---|---|
| `PLATTER_LOG=debug` | writes much more to the terminal and to `~/.local/state/platter/log`, **including names of files** |
| `PLATTER_TIMING=1` | prints the time to the first frame |
| `RUST_BACKTRACE=1` | shows where a panic came from |

To try something without touching your settings or your Trash, start it in a home of its own:

```sh
h=$(mktemp -d)
env HOME=$h XDG_CONFIG_HOME=$h/config XDG_DATA_HOME=$h/data XDG_STATE_HOME=$h/state XDG_CACHE_HOME=$h/cache \
    target/quick/platter "$h"
```

## Test

`make check` runs what a change has to pass: format, clippy without warnings, all tests, and the documentation. [TEST_PLAN.md](TEST_PLAN.md) explains the kinds of tests and which of them need more than `cargo test`.

Rules for tests:

* **Never use real files.** Start with `setup()` from `tests/common`: it makes an empty folder, and stops if the Trash or the settings would be the real ones.
* Window tests (`tests/ui.rs`, `tests/window_programs.rs`) run without a screen. They see made-up drives and no installed programs, so nothing can be opened, mounted or ejected by accident.
* Do not wait a fixed time for something to happen. Use `until`, which waits for the thing itself. The tests also have to pass on a busy computer.
* No wait without an end. To do something in the middle of a job, use `in_the_middle` or `while_paused` from `tests/common`. They end if the job never gets that far, for example because the drive is too small, and say why.
* Errors of the system are made with `strace` (`tests/faults.rs`): it lets a call fail, or kills the program in the middle of it. Without `strace` these tests are skipped, and say so.
* The random test (`scripts/test-monkey.sh`) clicks and types anything anywhere, "Empty Trash" included. It must only run in its sandbox, which the script sets up, and refuses to start elsewhere.

## Add a feature

As an example, an entry "Copy name" in the right-click menu:

1. **`src/core`**: put the work there if there is any, with a unit test. Return a `Result` with a sentence that can be shown.
2. **`src/ui/mod.rs`**: add a variant to `Action`.
3. **`src/ui/run.rs`**: carry it out. If it can take longer than a blink, start a thread and answer with a `Msg`, which `messages.rs` takes in.
4. **`src/ui/menus.rs`**: add the line with `self.pick(…)`. A shortcut goes to `keys.rs`, and into the list for F1 in `dialogs.rs`.
5. **`tests/ui.rs`**: click it in a test. Give controls that are only painted a name with `theme::named`, otherwise neither the tests nor a screen reader can find them.
6. **`docs/FEATURE_INVENTORY.md`** and **`CHANGELOG.md`**: add a line.

Something new to do with files is a variant of `Op` in `src/core/ops/mod.rs` instead. It has to:

* write under a temporary name (`unfinished::TempFile`, or `Copies`) and rename at the end with `ops::publish` or `identity::rename_this`,
* tell `Copies` about everything it makes in there, as only that is removed again,
* remember items by their `Identity`, not only by their path, and take away only through `aside::Asides`, never with `remove_file` or `remove_dir_all` on a path,
* let an original go only through `originals::give_up`: the same size and date prove nothing,
* look at `progress.cancelled()` often enough to stop within a moment,
* say what went wrong with which item in `Outcome::errors` and go on with the rest,
* return an `Undo` (with `made` and `went`, which note the item too), or explain in the dialog that it cannot be undone.

## Style

* `cargo fmt` decides the layout.
* Comments say why, not what. Every public item has one line.
* Words for the user are plain: say what happened and what it means for the files, without error numbers or jargon.
* No `unwrap` or `expect` on anything that comes from outside the program. `unsafe` needs a `SAFETY` comment.
* A new dependency needs a reason. `cargo deny check` must accept its licence.
