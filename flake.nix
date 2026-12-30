{
  description = "Tools to build and test nanny_payroll";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { nixpkgs, ... }:
    let
      systems = [
        "aarch64-darwin"
        "x86_64-linux"
        "aarch64-linux"
      ];
      eachSystem = nixpkgs.lib.genAttrs systems;
    in
    {
      devShells = eachSystem (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
        in
        {
          default = pkgs.mkShell {
            packages = [
              # Reads rust-toolchain.toml, which holds the Rust version, components and targets.
              pkgs.rustup
              # Must match the wasm-bindgen version in crates/adapters/web/Cargo.toml.
              pkgs.wasm-bindgen-cli_0_2_130
              # The parity check and the browser tests; the same major version as CI.
              pkgs.nodejs_22
              # Serves the built site locally.
              pkgs.python3
            ];
          };
        }
      );
    };
}
