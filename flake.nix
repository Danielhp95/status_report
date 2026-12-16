{
  description = "agent-status: a live status pane for Claude Code sessions";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAll = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAll (pkgs: {
        default = pkgs.python3Packages.callPackage ./nix/package.nix { };
      });

      # Building it runs the tests and flake8.
      checks = forAll (pkgs: {
        default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
      });

      # The `hooks` object for Claude Code's settings, pointing at a given
      # agent-status package; and the lines for CLAUDE.md.
      lib.hooksWith =
        package:
        builtins.fromJSON (
          builtins.replaceStrings [ "@agentStatus@" ] [ "${package}/bin/agent-status" ] (
            builtins.readFile ./nix/hooks.json
          )
        );
      lib.contextSnippet = builtins.readFile ./nix/context.md;

      homeManagerModules.default = {
        key = "agent-status";
        imports = [ (import ./nix/module.nix self) ];
      };

      devShells = forAll (pkgs: {
        default = pkgs.mkShell {
          packages = [
            (pkgs.python3.withPackages (ps: [ ps.flake8 ]))
            pkgs.tmux
          ];
        };
      });
    };
}
