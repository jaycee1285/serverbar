{
  description = "Serverbar — system-tray daemon/process monitor (GTK4 + Rust)";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs = { self, nixpkgs, flake-utils }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        pkgs = nixpkgs.legacyPackages.${system};
        lib = pkgs.lib;

        runtimeDeps = with pkgs; [
          gtk4
          glib
          cairo
          pango
          gdk-pixbuf
          graphene
          dbus
          procps
          libnotify
        ];

        unwrapped = pkgs.rustPlatform.buildRustPackage {
          pname = "serverbar-unwrapped";
          version = "0.1.0";
          src = ./.;
          cargoLock.lockFile = ./Cargo.lock;

          nativeBuildInputs = with pkgs; [
            pkg-config
          ];

          buildInputs = runtimeDeps;
        };
      in {
        devShells.default = pkgs.mkShell {
          nativeBuildInputs = with pkgs; [
            rustc
            cargo
            rust-analyzer
            clippy
            rustfmt
            pkg-config
          ];

          buildInputs = runtimeDeps;

          RUST_LOG = "serverbar=debug";
          PKG_CONFIG_PATH = lib.makeSearchPathOutput "dev" "lib/pkgconfig" runtimeDeps;
        };
        packages.default = pkgs.symlinkJoin {
          name = "serverbar";
          paths = [ unwrapped ];
          nativeBuildInputs = [ pkgs.makeWrapper ];
          postBuild = ''
            wrapProgram $out/bin/serverbar \
              --set GTK_THEME Adwaita
          '';
        };
      });
}
