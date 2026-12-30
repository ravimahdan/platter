# For NixOS and Nix. From the folder of the project:
#   nix-build -E 'with import <nixpkgs> {}; callPackage ./packaging/nix/package.nix {}'
# For nixpkgs, replace `src` with fetchFromGitHub.
{
  lib,
  rustPlatform,
  python3,
  makeWrapper,
  pkg-config,
  zstd,
  libGL,
  libxkbcommon,
  wayland,
  libx11,
  libxcursor,
  libxi,
  libxcb,
}:
let
  top = ../..;
  manifest = lib.importTOML (top + "/Cargo.toml");
in
rustPlatform.buildRustPackage {
  pname = "platter";
  version = manifest.package.version;

  src = lib.fileset.toSource {
    root = top;
    fileset = lib.fileset.unions [
      (top + "/Cargo.toml")
      (top + "/Cargo.lock")
      (top + "/CHANGELOG.md")
      (top + "/README.md")
      (top + "/assets")
      (top + "/packaging")
      (top + "/scripts")
      (top + "/src")
      (lib.fileset.maybeMissing (top + "/LICENSE"))
    ];
  };
  cargoLock.lockFile = top + "/Cargo.lock";

  nativeBuildInputs = [
    python3
    makeWrapper
    pkg-config
  ];
  # nixpkgs tells the crate zstd-sys to use the library of the system.
  buildInputs = [ zstd ];
  cargoTestFlags = [ "--lib" ];

  installPhase = ''
    runHook preInstall
    patchShebangs scripts
    export BINARY=$(find "$PWD/target" -path "*/release/platter" -type f | head -n 1) DIST=$PWD/dist
    scripts/stage.sh "$out" ""
    runHook postInstall
  '';
  # These are loaded when it starts, so the linker does not know them.
  postFixup = ''
    wrapProgram $out/bin/platter --prefix LD_LIBRARY_PATH : ${
      lib.makeLibraryPath [
        libGL
        libxkbcommon
        wayland
        libx11
        libxcursor
        libxi
        libxcb
      ]
    }
  '';

  meta = {
    inherit (manifest.package) description;
    license = lib.licenses.gpl3Plus;
    mainProgram = "platter";
    platforms = lib.platforms.linux;
  };
}
