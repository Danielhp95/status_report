# agent-status: the hook/put CLI and the live view. Building runs the tests.
{
  lib,
  rustPlatform,
  tmux,
  makeWrapper,
}:
let
  manifest = (lib.importTOML ../Cargo.toml).package;
in
rustPlatform.buildRustPackage {
  pname = manifest.name;
  inherit (manifest) version;
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../src
      ../nix/hooks.json
    ];
  };
  cargoLock.lockFile = ../Cargo.lock;
  nativeBuildInputs = [ makeWrapper ];
  nativeCheckInputs = [ tmux ];
  # `open` splits the session's tmux pane.
  postInstall = ''
    wrapProgram $out/bin/agent-status --suffix PATH : ${lib.makeBinPath [ tmux ]}
  '';
  meta = {
    description = manifest.description;
    mainProgram = "agent-status";
  };
}
