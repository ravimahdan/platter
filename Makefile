# Everything that is done more than once. `make help` lists it.
CARGO ?= cargo
export DIST ?= $(CURDIR)/dist

.DEFAULT_GOAL := help
.PHONY: help build release run format format-check lint test test-more test-drives test-servers test-wayland coverage docs check audit \
        package deb rpm tar appimage flatpak source sums version screenshots clean

help: ## Show this list
	@awk -F ':.*## ' '/^[a-z-]+:.*## / { printf "  make %-14s %s\n", $$1, $$2 }' $(MAKEFILE_LIST)

build: ## Build quickly, for trying things out
	$(CARGO) build --profile quick --locked

release: ## Build the real thing
	$(CARGO) build --release --locked

run: ## Build quickly and start it; FOLDER=… opens a folder
	$(CARGO) run --profile quick --locked -- $(FOLDER)

format: ## Lay out the code
	$(CARGO) fmt

format-check:
	$(CARGO) fmt --check

lint: ## Look for mistakes; warnings count as errors
	$(CARGO) clippy --all-targets --locked -- -D warnings

test: ## Run the tests that need nothing special
	$(CARGO) test --locked --no-fail-fast

test-more: ## A full drive, one that does not answer, 10,000 files and random use, in a sandbox (Linux with bubblewrap and systemd)
	scripts/test-full-disk.sh
	scripts/test-hung-drive.sh
	scripts/test-stress.sh 10000
	scripts/test-monkey.sh 30

test-drives: ## Six file systems, a stick that is pulled out and power cuts, in virtual machines (needs QEMU with KVM)
	scripts/test-drives.sh

test-servers: ## SSH and a Windows share in a container (needs Docker)
	scripts/test-servers.sh

test-wayland: ## Dragging, the clipboard and coming to the front on GNOME, KDE and Sway, in containers (needs Docker)
	scripts/test-wayland.sh

coverage: ## Measure which code the tests reach (needs cargo-llvm-cov)
	$(CARGO) llvm-cov --locked --html

docs: ## Build the documentation of the code
	RUSTDOCFLAGS="-D warnings" $(CARGO) doc --no-deps --locked

version: ## Check that the version is the same everywhere
	scripts/check-version.sh

check: format-check lint test docs version ## Everything a change has to pass

audit: ## Known problems and licences of the libraries (needs cargo-deny)
	$(CARGO) deny --locked check

package: ## Make all packages but the Flatpak, and SHA256SUMS
	$(MAKE) release
	$(MAKE) deb rpm tar appimage source BUILT=yes
	$(MAKE) sums

ifndef BUILT
deb rpm tar appimage: release
endif

deb: ## Make the .deb
	scripts/package-deb.sh

rpm: ## Make the .rpm
	scripts/package-rpm.sh

tar: ## Make the .tar.gz with the program
	scripts/package-tar.sh

appimage: ## Make the AppImage
	scripts/package-appimage.sh

flatpak: ## Make a Flatpak bundle (needs flatpak)
	scripts/package-flatpak.sh

source: ## Make the .tar.gz with the source, and the PKGBUILD
	scripts/package-source.sh
	scripts/make-pkgbuild.sh

sums: ## Write dist/SHA256SUMS
	cd "$(DIST)" && find . -maxdepth 1 -type f ! -name SHA256SUMS ! -name '*.part' -printf '%f\n' | LC_ALL=C sort | xargs -d '\n' sha256sum > SHA256SUMS

screenshots: ## Take the pictures for the documentation in a sandbox
	scripts/screenshots.sh

clean: ## Remove what was built: target/ and dist/
	$(CARGO) clean
	rm -rf -- "$(CURDIR)/dist"
