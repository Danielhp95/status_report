package main

import (
	"encoding/json"
	"image/color"
	"os"
	"path/filepath"
	"strconv"
	"strings"

	"charm.land/lipgloss/v2"
)

// Theme is the palette claude-sessions writes to ~/.config/claude-sessions/theme.json
// (the same file the Rust view reads), else built-in defaults.
type Theme struct {
	FG, Dim, Accent, Gold, Sage, Error, BG color.RGBA
}

func DarkTheme() Theme {
	return Theme{
		FG:     rgb(0xd8d0c0),
		Dim:    rgb(0x9a9288),
		Accent: rgb(0xe08060),
		Gold:   rgb(0xc8b468),
		Sage:   rgb(0x7aa88a),
		Error:  rgb(0xe05252),
		BG:     rgb(0x1c1b19),
	}
}

// LightTheme is used instead of the dark defaults when there is no theme.json
// and the terminal reports a light background.
func LightTheme() Theme {
	return Theme{
		FG:     rgb(0x2e2a25),
		Dim:    rgb(0x766d63),
		Accent: rgb(0xb4532f),
		Gold:   rgb(0x8c7420),
		Sage:   rgb(0x3d7a52),
		Error:  rgb(0xc0322f),
		BG:     rgb(0xf6f1e8),
	}
}

func rgb(n uint32) color.RGBA {
	return color.RGBA{R: uint8(n >> 16), G: uint8(n >> 8), B: uint8(n), A: 0xff}
}

func parseHex(s string) (color.RGBA, bool) {
	h, ok := strings.CutPrefix(strings.TrimSpace(s), "#")
	if !ok || len(h) != 6 {
		return color.RGBA{}, false
	}
	n, err := strconv.ParseUint(h, 16, 32)
	if err != nil {
		return color.RGBA{}, false
	}
	return rgb(uint32(n)), true
}

func themePath() string {
	base := os.Getenv("XDG_CONFIG_HOME")
	if base == "" {
		home, _ := os.UserHomeDir()
		base = filepath.Join(home, ".config")
	}
	return filepath.Join(base, "claude-sessions", "theme.json")
}

// LoadTheme reads theme.json over the dark defaults; found is false when there
// is no readable file (then the view may switch to the light defaults).
func LoadTheme(path string) (t Theme, found bool) {
	t = DarkTheme()
	b, err := os.ReadFile(path)
	if err != nil {
		return t, false
	}
	var m map[string]any
	if json.Unmarshal(b, &m) != nil {
		return t, false
	}
	set := func(key string, dst *color.RGBA) {
		if s, ok := m[key].(string); ok {
			if c, ok := parseHex(s); ok {
				*dst = c
			}
		}
	}
	set("fg", &t.FG)
	set("fgDim", &t.Dim)
	set("accent", &t.Accent)
	set("gold", &t.Gold)
	set("sage", &t.Sage)
	set("error", &t.Error)
	set("bg", &t.BG)
	return t, true
}

// mix blends a toward b by f (0 = a, 1 = b).
func mix(a, b color.RGBA, f float64) color.RGBA {
	l := func(x, y uint8) uint8 { return uint8(float64(x)*(1-f) + float64(y)*f + 0.5) }
	return color.RGBA{R: l(a.R, b.R), G: l(a.G, b.G), B: l(a.B, b.B), A: 0xff}
}

// Styles derived from a theme: hierarchy from dim and bold first, hue second.
type Styles struct {
	T        Theme
	FG       lipgloss.Style
	Dim      lipgloss.Style
	Faint    lipgloss.Style // borders and rules: dim pulled toward the background
	Bold     lipgloss.Style
	Accent   lipgloss.Style
	AccentB  lipgloss.Style
	Gold     lipgloss.Style
	GoldB    lipgloss.Style
	Sage     lipgloss.Style
	Error    lipgloss.Style
	ErrorB   lipgloss.Style
	Title    lipgloss.Style
	Loud     lipgloss.Style // the ask band: the one loud thing
	LoudSoft lipgloss.Style
	Unseen   lipgloss.Style
}

func NewStyles(t Theme) Styles {
	n := lipgloss.NewStyle
	faint := mix(t.Dim, t.BG, 0.45)
	return Styles{
		T:        t,
		FG:       n().Foreground(t.FG),
		Dim:      n().Foreground(t.Dim),
		Faint:    n().Foreground(faint),
		Bold:     n().Foreground(t.FG).Bold(true),
		Accent:   n().Foreground(t.Accent),
		AccentB:  n().Foreground(t.Accent).Bold(true),
		Gold:     n().Foreground(t.Gold),
		GoldB:    n().Foreground(t.Gold).Bold(true),
		Sage:     n().Foreground(t.Sage),
		Error:    n().Foreground(t.Error),
		ErrorB:   n().Foreground(t.Error).Bold(true),
		Title:    n().Foreground(t.Dim).Bold(true),
		Loud:     n().Foreground(t.BG).Background(t.Gold).Bold(true),
		LoudSoft: n().Foreground(t.BG).Background(t.Gold),
		Unseen:   n().Foreground(t.Accent).Bold(true),
	}
}

// Pill is a status chip: the state's colour on a faint tint of it.
func (s Styles) Pill(c color.RGBA, bold bool) lipgloss.Style {
	return lipgloss.NewStyle().Foreground(c).Background(mix(s.T.BG, c, 0.18)).Bold(bold)
}
