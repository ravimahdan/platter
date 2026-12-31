# Making a release

For maintainers. A person decides about every release: the workflow makes a draft, and nothing is public before you press the button.

## Before the first release

The owner has decided these on 30 December 2026, and they are in place. Only the private reports are still to be switched on, which GitHub offers once the repository is public. `scripts/check-version.sh vX.Y.Z` and `scripts/check-metadata.sh vX.Y.Z` refuse a release if one is missing.

| What | Where |
|---|---|
| Licence | the text as `LICENSE`, `license = "…"` in `Cargo.toml`, and the last part of `README.md` |
| Address of the repository | `repository = "…"` in `Cargo.toml` |
| Application ID, in reverse order of a domain or account you own, such as `io.github.NAME.Platter` | `packaging/app-id`. **Never change it later**: menus, settings of the desktop and Flathub know the app by it |
| Name and address for the packages | `packaging/deb/maintainer` |
| Private reports | on GitHub: Settings → Security → Private vulnerability reporting |

`publish = false` in `Cargo.toml` keeps it off crates.io. Remove it only if you want it there.

## Every release

1. **Check.** `make check`, `make test-more`, `make test-drives`, `make test-wayland`, `make audit`. Go through [MANUAL_TESTING.md](MANUAL_TESTING.md) on a real desktop.
2. **Version.** Change it in `Cargo.toml` only, run `cargo check` so that `Cargo.lock` follows, and change the names of files in `INSTALL.md` and the downloads in `README.md`. `make version` says what was forgotten.
   * Third number: only faults fixed. Second: something new. First: something works differently or is gone.
3. **Changelog.** Turn `## [Unreleased]` into `## [X.Y.Z] - YEAR-MONTH-DAY`, and add an empty `## [Unreleased]` above. The packages take their date from this line. Put two or three sentences about it into `packaging/linux/platter.metainfo.xml.in`.
4. **Tag.** `git tag -s vX.Y.Z -m "Platter X.Y.Z"` and push the tag. Without a key for signing, `-a` instead of `-s`.
5. **Wait** for the workflow "Release". It checks the version, runs all tests, makes the packages in a container with an old glibc, installs each one in fresh containers, and makes a **draft** with packages, checksums and the list of libraries (SBOM).
6. **Look at the draft.** Download one package, compare the checksum, install it, use it.
7. **Publish** it.

## Test versions

A version such as `0.1.0-rc.1` is for people who want to try the next one early. The steps are the same, with these differences:

* In the packages it is written as `0.1.0~rc.1` (Arch: `0.1.0rc.1`), so that every system takes 0.1.0 for the newer one. The names of the files keep the hyphen, because GitHub changes a `~` in them. The scripts do both.
* The workflow marks the draft as a pre-release, so GitHub does not offer it as the latest version. Leave it so.
* The next one is `rc.2`. For the real version, take the ending away.

As long as the repository is private, only people you have invited can see a release and download from it, even after it has been published.

## If something is wrong afterwards

Do not replace files of a release that is public; people compare checksums. Mark it as broken in its description, fix it, and make the next version.

## Making the packages on your own computer

```sh
scripts/build-portable.sh                                   # in a container, for glibc 2.28 and later
export BINARY=target/portable/release/platter
make deb tar appimage flatpak source sums BUILT=yes
scripts/build-portable.sh env BINARY=$BINARY scripts/package-rpm.sh    # if you have no rpmbuild
scripts/test-package.sh debian:13 dist/platter_*.deb        # and so on, for each
```

`make package` does it without a container. Those packages need at least the glibc of your own system (the `.deb` says so), and the program in them holds paths of your computer, with your user name. Do not publish them. Remove `dist/` first if there is something old in it.

## Stores

None of these has been done yet. Each needs an account, and a public release first.

| Store | What to do |
|---|---|
| AUR | `make source` writes `dist/arch/PKGBUILD`. With a public release, set its `source` to the address of the archive, run `makepkg --printsrcinfo > .SRCINFO`, and push both |
| Flathub | [packaging/flatpak/README.md](../packaging/flatpak/README.md) |
| Nix | [packaging/nix/package.nix](../packaging/nix/package.nix) is a start for nixpkgs |
| Debian, Fedora | they build every library on their own, and need a person who looks after the package there. The files here are for direct download |
| Snap | not planned: a file manager has to see all files and start any program, which needs `classic` confinement. The people of the store have to approve that |
