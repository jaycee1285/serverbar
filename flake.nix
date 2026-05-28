{
  description = "Serverbar — GTK4 system tray daemon — migrated";

  # To activate:
  #   cp flake.nix flake.nix.bak && cp flake.nix.proposed flake.nix
  #   nix flake update config
  # To revert:
  #   cp flake.nix.bak flake.nix && rm flake.nix.bak

  inputs = {
    config.url = "github:jaycee1285/config";
    nixpkgs.follows = "config/nixpkgs";
    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs = { self, nixpkgs, config, flake-utils }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        pkgs = nixpkgs.legacyPackages.${system};
        lib = pkgs.lib;
        libs = config.lib.runtimeLibs pkgs;
        runtimeDeps = libs.gtk4 ++ libs.serverbar-extra;

        unwrapped = pkgs.rustPlatform.buildRustPackage {
          pname = "serverbar-unwrapped";
          version = "0.1.0";
          src = ./.;
          cargoLock.lockFile = ./Cargo.lock;

          nativeBuildInputs = with pkgs; [ pkg-config ];
          buildInputs = runtimeDeps;
        };
      in {
        libs.declared = {
          categories = [ "gtk4" "serverbar-extra" ];
          local = [];
        };

        devShells.default = pkgs.mkShell {
          nativeBuildInputs = with pkgs; [
            rustc cargo rust-analyzer clippy rustfmt pkg-config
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
