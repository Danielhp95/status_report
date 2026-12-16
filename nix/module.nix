# home-manager module: the agent-status package and its skill. The hooks
# (managed settings) and the CLAUDE.md lines are exposed read-only for the
# config that owns those files to put in place.
self:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.programs.agent-status;
in
{
  options.programs.agent-status = {
    enable = lib.mkEnableOption "agent-status, a live status pane for Claude Code sessions";
    view = lib.mkOption {
      type = lib.types.enum [
        "gloss"
        "classic"
      ];
      default = "gloss";
      description = ''
        The look `agent-status open` starts the pane in: gloss (cards) or classic.
        AGENT_STATUS_VIEW still overrides it per session.
      '';
    };
    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.default.override { defaultView = cfg.view; };
      description = "The agent-status package.";
    };
    hooks = lib.mkOption {
      type = lib.types.attrs;
      readOnly = true;
      default = self.lib.hooksWith cfg.package;
      description = "The `hooks` object for Claude Code's settings (managed settings recommended).";
    };
    contextSnippet = lib.mkOption {
      type = lib.types.str;
      readOnly = true;
      default = self.lib.contextSnippet;
      description = "Lines for ~/.claude/CLAUDE.md that teach every session about the pane.";
    };
  };

  config = lib.mkIf cfg.enable {
    home.packages = [ cfg.package ];
    home.file.".claude/skills/agent-status/SKILL.md".source = ../skill/SKILL.md;
  };
}
