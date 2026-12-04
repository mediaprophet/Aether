{
  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixpkgs-unstable";
    flake-parts.url = "github:hercules-ci/flake-parts";
    systems.url = "github:nix-systems/default";

    rust-overlay.url = "github:oxalica/rust-overlay";
    crane.url = "github:ipetkov/crane";
  };

  outputs =
    inputs:
    inputs.flake-parts.lib.mkFlake { inherit inputs; } {
      systems = import inputs.systems;

      perSystem =
        {
          self',
          system,
          ...
        }:
        let
          pkgs = import inputs.nixpkgs {
            inherit system;
            overlays = [
              inputs.rust-overlay.overlays.default
            ];
          };
          lib = pkgs.lib;
          # Keep in sync with `rust_stable` in .github/workflows/main.yml
          # (the workspace also declares rust-version = "1.99.0", so anything
          # below 1.99 will fail to build).
          rustToolchain = pkgs.rust-bin.stable."1.99.1".default.override {
            extensions = [
              "rust-src"
              "rust-analyzer"
              "clippy"
            ];
          };
          craneLib = (inputs.crane.mkLib pkgs).overrideToolchain rustToolchain;
          rustBuildInputs = [
            pkgs.openssl
            pkgs.zlib
            pkgs.libiconv
            pkgs.pkg-config
          ]
          ++ lib.optionals pkgs.stdenv.isLinux [
            pkgs.glib
            pkgs.gtk3
            pkgs.libsoup_3
            pkgs.webkitgtk_4_1
            pkgs.xdotool
          ]
          ++ lib.optionals pkgs.stdenv.isDarwin [
            pkgs.apple-sdk
            pkgs.libiconv
          ];

          cargoToml = builtins.fromTOML (builtins.readFile ./Cargo.toml);
          fullSrc = pkgs.lib.cleanSource ./.;
          cargoSrc = craneLib.cleanCargoSource fullSrc;

          cargoVendorDir = craneLib.vendorCargoDeps {
            src = cargoSrc;
            overrideVendorGitCheckout =
              _ps: drv:
              drv.overrideAttrs (old: {
                postPatch = (old.postPatch or "") + ''
                  find . -name 'Cargo.toml.orig' -delete
                  rm -rf sensing-vendor-drafts-archive
                  if [ -d crates/asset-production-vibe ]; then
                    rm -rf checks
                    for d in crates/*; do
                      case "$(basename "$d")" in
                        gpu-command-profiler|gpu-device-context|pixel-buffer-output|pixel-window-render-adapter|vector-compute-renderer|vector-compute-shaders|vector-cpu-render-adapter|vector-gpu-render-adapter|vector-hybrid-render-adapter|vector-hybrid-renderer|vector-hybrid-shaders|vector-skia-render-adapter)
                          cp -f LICENSE "$d/LICENSE"
                          sed -i 's|\.\./\.\./LICENSE|LICENSE|g' "$d/Cargo.toml"
                          ;;
                        *)
                          rm -rf "$d"
                          ;;
                      esac
                    done
                    cat > Cargo.toml <<'EOF'
[workspace]
resolver = "3"
members = ["crates/*"]

[workspace.package]
version = "0.1.0"
edition = "2024"
rust-version = "1.99"
authors = ["Timothy Charles Holborn <timothy.holborn@gmail.com>"]
license = "CC-BY-NC-ND-4.0"
license-file = "LICENSE"

[workspace.dependencies]
serde = { version = "1.0.228", features = ["derive"] }

[workspace.lints.rust]
unsafe_code = "forbid"
EOF
                  fi
                '';
              });
          };

          commonArgs = {
            src = fullSrc;
            inherit cargoVendorDir;
            strictDeps = true;
            dontUseCmakeConfigure = true;
            buildInputs = rustBuildInputs;
            nativeBuildInputs = [
              pkgs.pkg-config
              pkgs.cmake
              pkgs.perl
            ]
            ++ lib.optionals pkgs.stdenv.hostPlatform.isx86 [
              pkgs.nasm
            ];
          };

          cargoArtifacts = craneLib.buildDepsOnly (
            commonArgs
            // {
              src = cargoSrc;
              pname = "aether-deps";
              version = cargoToml.workspace.package.version;
              cargoExtraArgs = "--locked --package aether-cli --features no-downloads";
              doCheck = false;
            }
          );

          rustPackage =
            package:
            {
              binary ? package,
              features ? [ ],
            }:
            craneLib.buildPackage (
              commonArgs
              // {
                pname = package;
                version = cargoToml.workspace.package.version;
                inherit cargoArtifacts;
                cargoExtraArgs = "--locked --package ${package} ${
                  lib.concatStringsSep " " (map (f: "--features ${f}") features)
                }";
                doCheck = false; # Disable tests to avoid building deps for them
                installPhaseCommand = ''
                  mkdir -p $out/bin
                  cp target/release/${binary} $out/bin/
                '';
              }
            );
        in
        {
          packages.aether-cli =
            (rustPackage "aether-cli" {
              binary = "dx";
              features = [ "no-downloads" ];
            }).overrideAttrs
              (_: {
                # The nix sandbox has no .git and no .cargo_vcs_info.json, so
                # build.rs has nothing to derive the commit from. Pass the
                # flake's own input rev through the env-var override path.
                # `self.rev` is set on a clean tree; `dirtyRev` on a dirty one
                # (and includes a `-dirty` suffix, which build.rs accepts).
                AETHER_CLI_GIT_SHA = inputs.self.rev or inputs.self.dirtyRev or "";
              });
          packages.default = self'.packages.aether-cli;
          checks.aether-cli = self'.packages.aether-cli;

          devShells.default = pkgs.mkShell {
            name = "aether-dev";
            buildInputs = rustBuildInputs;
            nativeBuildInputs = [
              # Add shell dependencies here
              rustToolchain
            ];
            shellHook = ''
              # For rust-analyzer 'hover' tooltips to work.
              export RUST_SRC_PATH="${rustToolchain}/lib/rustlib/src/rust/library";
            '';
          };
        };
    };
}
