# agent-status for the Python package set it is called from. The check phase
# runs the tests and flake8; tmux is what `agent-status open` splits.
{
  lib,
  buildPythonApplication,
  setuptools,
  flake8,
  tmux,
}:
buildPythonApplication {
  pname = "agent-status";
  version = builtins.head (
    builtins.match ''.*__version__ = "([^"]+)".*'' (builtins.readFile ../status_report/__init__.py)
  );
  pyproject = true;
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../pyproject.toml
      ../status_report
      ../tests
      ../nix/hooks.json
    ];
  };
  build-system = [ setuptools ];
  nativeCheckInputs = [
    flake8
    tmux
  ];
  checkPhase = ''
    runHook preCheck
    python -m unittest discover -s tests -t . -v
    flake8 --ignore E501,W503 status_report tests
    runHook postCheck
  '';
  pythonImportsCheck = [ "status_report" ];
  makeWrapperArgs = [
    "--suffix"
    "PATH"
    ":"
    (lib.makeBinPath [ tmux ])
  ];
  meta = {
    description = "A live status pane for Claude Code sessions";
    mainProgram = "agent-status";
  };
}
