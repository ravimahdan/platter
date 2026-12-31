# Building Platter

## What you need

* **Rust 1.95 or later**, from [rustup](https://rustup.rs). The Rust in most distributions is older.
* **A C compiler**, for parts of the libraries that compress and unpack.

| System | Command |
|---|---|
| Debian, Ubuntu, Linux Mint | `sudo apt install gcc libc6-dev make` |
| Fedora, Rocky Linux, AlmaLinux | `sudo dnf install gcc make` |
| openSUSE | `sudo zypper install gcc make` |
| Arch Linux | `sudo pacman -S gcc make` |

Nothing else is needed: X11, Wayland and OpenGL are looked for when the program starts.

## Build

```sh
cargo build --release          # target/release/platter, one to three minutes
cargo build --profile quick    # target/quick/platter, for trying things out
```

`./run.sh` builds if needed and starts it. `./run.sh --add-to-menu` installs it for you only and adds it to the applications menu, `./run.sh --remove-from-menu` takes it away again.

## Packages

`make help` lists everything. The finished files are in `dist/`.

| Command | Makes | Needs |
|---|---|---|
| `make deb` | `.deb` | `dpkg-deb` |
| `make rpm` | `.rpm` | `rpmbuild` |
| `make tar` | `.tar.gz` | nothing more |
| `make appimage` | AppImage | `mksquashfs`, and the network the first time |
| `make flatpak` | Flatpak bundle | `flatpak`, and `librsvg2-common` for the icon, which desktops have |
| `make source` | the source as `.tar.gz`, and a `PKGBUILD` | nothing more |
| `make package` | all but the Flatpak, and `SHA256SUMS` | the ones above |

A program needs at least the glibc of the system it was built on. To make packages that also run on older systems, build on an old one, as the release workflow does with AlmaLinux 8. `docs/RELEASING.md` explains it.

## When it fails

| Message | Reason |
|---|---|
| `package requires rustc 1.95` although a newer one is installed | another `rustc` comes first on your `PATH`: `export PATH="$HOME/.cargo/bin:$PATH"` |
| `linker cc not found` | there is no C compiler |
| `failed to fetch` | the first build downloads the libraries. `cargo fetch` does only that; afterwards `cargo build --offline` works |

Tests and everything else for changing the code are in [docs/DEVELOPING.md](docs/DEVELOPING.md).
