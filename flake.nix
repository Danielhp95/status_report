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
        default = pkgs.callPackage ./nix/package.nix {
          viewGo = pkgs.callPackage ./nix/package-go.nix { };
        };
        view-go = pkgs.callPackage ./nix/package-go.nix { };
      });

      # Building it runs the tests.
      checks = forAll (pkgs: {
        default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
      });

      # The `hooks` object for Claude Code's settings, pointing at a given
      # agent-status package; and the lines for CLAUDE.md. (fromJSON refuses a
      # string that names a store path, so the path goes into each command
      # after parsing.)
      lib.hooksWith =
        package:
        builtins.mapAttrs (
          _:
          map (
            entry:
            entry
            // {
              hooks = map (
                h:
                h
                // {
                  command = builtins.replaceStrings [ "@agentStatus@" ] [ "${package}/bin/agent-status" ] h.command;
                }
              ) entry.hooks;
            }
          )
        ) (builtins.fromJSON (builtins.readFile ./nix/hooks.json));
      lib.contextSnippet = builtins.readFile ./nix/context.md;

      homeManagerModules.default = {
        key = "agent-status";
        imports = [ (import ./nix/module.nix self) ];
      };

      devShells = forAll (pkgs: {
        default = pkgs.mkShell {
          packages = [
            pkgs.cargo
            pkgs.rustc
            pkgs.clippy
            pkgs.rustfmt
            pkgs.gcc
            pkgs.tmux
            pkgs.hyperfine
          ];
        };
      });
    };
}
