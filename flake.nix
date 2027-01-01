{
  description = "Waytok — visual automation for Wayland";
  inputs.nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      eachSystem = nixpkgs.lib.genAttrs [
        "x86_64-linux"
        "aarch64-linux"
      ];
      module =
        home:
        {
          config,
          lib,
          pkgs,
          ...
        }:
        let
          cfg = config.programs.waytok;
        in
        {
          options.programs.waytok = {
            enable = lib.mkEnableOption "Waytok";
            package = lib.mkOption {
              type = lib.types.package;
              default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
              defaultText = lib.literalExpression "waytok.packages.${pkgs.stdenv.hostPlatform.system}.default";
              description = "Waytok desktop package.";
            };
          };
          config = lib.mkIf cfg.enable (
            if home then
              { home.packages = [ cfg.package ]; }
            else
              { environment.systemPackages = [ cfg.package ]; }
          );
        };
    in
    {
      packages = eachSystem (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
        in
        {
          default = pkgs.callPackage ./nix/package.nix { };
        }
      );
      devShells = eachSystem (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
        in
        {
          default = pkgs.mkShell {
            inputsFrom = [ self.packages.${system}.default ];
            packages = with pkgs; [
              clippy
              rustfmt
              grim
              wtype
              wayland-utils
              coreutils
            ];
            ORT_DYLIB_PATH = "${pkgs.onnxruntime}/lib/libonnxruntime.so";
          };
        }
      );
      nixosModules.default = module false;
      homeManagerModules.default = module true;
    };
}
