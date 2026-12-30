# For the independent re-verification

**Status: READY FOR INDEPENDENT FINAL REVERIFICATION.** That is a request to look again, not an approval. B21 is open and blocks a release whatever the result is.

## What to check

| | |
|---|---|
| Audited | Platter 0.1.0, `platter-0.1.0.tar.gz`, SHA-256 `105adcffd419c56e13afb6b297a8389519754c5e4ff1b199c057cfe4e64f1dff` |
| Corrected | Platter 0.1.0, the same version: a new one is for the owner to decide |
| Source | the working tree this file is in. It is not a Git repository, so [SOURCE-SHA256SUMS](SOURCE-SHA256SUMS) identifies it: all files but `remediation/`, `dist/` and `target/`. Check with `sha256sum -c remediation/SOURCE-SHA256SUMS` in the top folder |
| SHA-256 of that list | given with the hand-over |
| Libraries | `Cargo.toml` and `Cargo.lock` are byte for byte those that were audited |
| Packages | in a folder of their own, with `SHA256SUMS`; see [COMPATIBILITY_TEST_REPORT.md](COMPATIBILITY_TEST_REPORT.md). **Not those in `dist/`**: these are the audited ones |
| The audit | its files were not changed |

## Dispositions

| Status | Findings |
|---|---|
| FIXED AND VERIFIED | B01–B20, B22, B23, B24 |
| FIXED — PARTIALLY VERIFIED | B25 |
| UNRESOLVED | **B21** (owner) |
| BLOCKED, NOT REPRODUCED, DUPLICATE, INVALID | none |

"Verified" is by the one who corrected them. Older findings (F03–F43) and the new ones (R01–R11) are in the [register](DEFECT_RESOLUTION_REGISTER.md), with files, functions and tests for each. The files are listed in [CHANGES_SUMMARY.md](CHANGES_SUMMARY.md).

## Where to begin

In this order, as these are the places where a mistake would cost files:

1. `src/core/ops/originals.rs`: may an original go? `check` and `remove`.
2. `src/core/identity.rs`: is this still the same item? On FAT and exFAT, numbers of files are not lasting; see how trust in them depends on the file system.
3. `src/core/ops/names.rs`: `without_flag`, `folder_without_flag`, `file_without_links`, for drives that cannot promise not to replace.
4. `src/core/unfinished.rs`: what is removed or renamed at the next start.
5. `src/core/trash.rs` and `src/core/reach.rs`: going to a folder without following a link.
6. `src/core/ops/mod.rs`: `delete`, `empty_trash`, `undo`.
7. `scripts/install.sh`.

What I would try to break: exchanging things *between* two steps that the tests do not separate; three errors one after the other; drives that say they can do something and then do not.

## How to bring back the dangerous cases

Each of these fails on the audited source and passes on this one. To see that, copy the test files and `tests/common/` into a copy of the audited source. All use temporary folders; `tests/common/mod.rs` sends the Trash and the settings there too and stops if that fails.

| Finding | Command |
|---|---|
| B01, B02 | `cargo test --locked --test audit_window b0` |
| B03 | `cargo test --locked --test audit b03`, and `--test faults b03` |
| B04 | `cargo test --locked --test audit b04` |
| B05, B06 | `cargo test --locked --test audit b05`, `… b06` |
| B07 | `cargo test --locked --test audit b07` |
| B08, B09 | `cargo test --locked --test audit b08`, `… b09` |
| B10 | `cargo test --locked --test faults b10`. It is a race: on the old code, run it a few times |
| B11 | `cargo test --locked --test installer` |
| B12, B13, B14, B16, B18 | `cargo test --locked --test faults` (needs `strace`) |
| B15, B17, B19, B20, B23 | `cargo test --locked --test audit b15`, and so on |
| B22, B24 | `cargo test --locked --test packaging` |
| R01 | `scripts/test-drives.sh drives` |
| R02 | `scripts/test-hung-drive.sh` |
| R11 | `cargo test --locked --test file_ops renaming_very` |

**Does the power cut test find anything?** In a copy, take out the call of `syncfs` in `finish` (`src/core/ops/transfer.rs`). `scripts/test-drives.sh power` must then fail.

## All commands

```sh
cargo fmt --all -- --check
cargo check --workspace --all-targets --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo test --workspace --release --locked
cargo build --release --locked
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
cargo +1.95 check --all-targets --locked
cargo audit; cargo deny check
make test-more                                        # bubblewrap, systemd
KERNEL=/path/to/a/readable/vmlinuz make test-drives   # QEMU with KVM
scripts/test-stress.sh 100000
scripts/test-package.sh debian:12 PACKAGE             # Docker or Podman
scripts/check-version.sh v0.1.0                       # must refuse
scripts/check-metadata.sh v0.1.0                      # must refuse
```

Expected: 376 tests pass, 0 fail, 6 are ignored. 15 of the 376 return at once if they are not in a sandbox or a virtual machine; the scripts run those.

## Limits

* One computer, one kernel (7.0), x86_64, virtual screens, virtual drives.
* No person has used the corrected program along [docs/MANUAL_TESTING.md](../docs/MANUAL_TESTING.md).
* `cargo nextest`, `cargo machete`, `shellcheck` and `actionlint` were not there.
* The gaps G01–G09, G12 and N06 of the audit are open; [REMAINING_ISSUES.md](REMAINING_ISSUES.md) says why.

## Blockers for a release

1. This re-verification.
2. B21, the decisions of the owner. They change the application ID and the packages, so **the final packages have to be looked at once more** after that.
