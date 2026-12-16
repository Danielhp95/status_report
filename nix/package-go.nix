# agent-status-view-go: the pane in Bubble Tea + Lip Gloss + Bubbles. It reads the
# view model from `agent-status snapshot`, so it needs agent-status on PATH, beside
# it, or in $AGENT_STATUS_BIN. Building runs the layout tests.
{ lib, buildGoModule }:
buildGoModule {
  pname = "agent-status-view-go";
  version = "0.1.0";
  src = lib.fileset.toSource {
    root = ../go;
    fileset = lib.fileset.unions [
      ../go/go.mod
      ../go/go.sum
      (lib.fileset.fileFilter (f: f.hasExt "go") ../go)
      ../go/testdata
    ];
  };
  vendorHash = "sha256-QGmXoBaz7qqrzhSFieG8UzxnqgXDAYKWpbzG+u4zjag=";
  env.CGO_ENABLED = 0;
  ldflags = [ "-s" "-w" ];
  meta = {
    description = "Live status pane for agent-status, in Charm's Bubble Tea";
    mainProgram = "agent-status-view-go";
  };
}
