{
  description = "view_alloc";
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { nixpkgs, ... }:
    let
      systems = [ "x86_64-linux" ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [
            cargo
            rustc
            clang
            pkg-config
            libbpf
            elfutils
            zlib
            linuxHeaders
            typst
            python3
          ];

          hardeningDisable = [ "all" ];
        };
      });
    };
}
