# agent-status: the hook/put CLI and the live view. Building runs the tests.
{
  lib,
  rustPlatform,
  tmux,
  makeWrapper,
  # the Bubble Tea view, linked in beside agent-status-view when given
  viewGo ? null,
  # the view `open` starts unless AGENT_STATUS_VIEW says otherwise: gloss, classic or go
  defaultView ? "gloss",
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
    wrapProgram $out/bin/agent-status --suffix PATH : ${lib.makeBinPath [ tmux ]} \
      --set-default AGENT_STATUS_VIEW ${lib.escapeShellArg defaultView}
  ''
  + lib.optionalString (viewGo != null) ''
    ln -s ${viewGo}/bin/agent-status-view-go $out/bin/agent-status-view-go
  '';
  meta = {
    description = manifest.description;
    mainProgram = "agent-status";
  };
}
