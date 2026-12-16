package main

import (
	"encoding/json"
	"fmt"
	"os"
	"strings"
	"testing"

	"charm.land/lipgloss/v2"
	"github.com/charmbracelet/x/ansi"
)

func ptr[T any](v T) *T { return &v }

// a working session with every panel: the layout's worst case
func busyVM() *ViewModel {
	return &ViewModel{
		V: 1, Session: "s", Title: "songbook",
		Header:  Header{State: "waiting_on_you", Alive: true, ElapsedS: ptr(754.0), LastPostAgeS: ptr(42.0)},
		Ask:     &Ask{Question: "Overwrite the existing README or append a new section?", Guess: ptr("append"), Default: ptr("append after 5m")},
		Goal:    ptr("songbook: add fuzzy search and keys commands, with tests + README"),
		Doing:   &Doing{Text: "Wiring the search command into the CLI", Posted: true},
		Running: &Cmd{Who: "", Summary: "pytest -q tests/", OK: true, AgeS: 12},
		Why:     ptr("search needs the index the keys command builds"),
		Next:    ptr("review both helpers' diffs"),
		Phase:   &Phase{Steps: []string{"plan", "build", "review", "verify"}, Current: ptr(1)},
		Progress: &Progress{Done: 31, Total: ptr(50.0), Unit: "files", Frac: ptr(0.62), Eta: ptr("~3m"),
			Rate: ptr("6 files/min"), StaleS: ptr(130.0), Spark: []float64{1, 2, 3, 2, 5, 4}},
		Watch: &Watch{Path: "/tmp/run/setup.log", Lines: []string{"fetch 3/4 lora.safetensors 120/360 MB", "fetch 3/4 lora.safetensors 121/360 MB"}, AgeS: ptr(31.0), Stalled: true},
		Plan: &Plan{Items: []Item{{"done", "Plan the commands"}, {"done", "Helper A: search + tests"}, {"doing", "Wire commands into songbook.py"},
			{"waiting", "Ask about README"}, {"todo", "Run all tests"}}, Done: 2, Total: 5},
		Investigation: &Investigation{Question: ptr("Why do two tests flake?"), Hypothesis: ptr("a shared temp dir"),
			Confidence: ptr("medium"), Evidence: []Item{{"for", "only fails in parallel"}, {"against", "seen once serially"}}},
		Agents: []AgentRow{
			{Name: "Implement songbook search and tests", Running: true, State: "working", Detail: "⧗ pytest tests/test_search.py · 4s", AgeS: 95, StepsDone: 2, StepsTotal: 4, Failures: 1, Timeline: []bool{false, false, true, true, true, true, true, true}},
			{Name: "Implement keys histogram and README", Running: false, State: "done", Detail: "keys.py and README done", AgeS: 300, TookS: ptr(41.0), Timeline: make([]bool, 8)},
		},
		Calls:    []string{"pytest goes in a temp venv outside the project"},
		Facts:    []string{"31 tests", "python 3.13"},
		Plots:    []Plot{{Path: "plots/keys.png", Caption: "key histogram"}},
		Activity: &Activity{Buckets: []uint32{1, 4, 0, 7, 6, 1, 0, 3}, BucketS: 30, Calls: 18, Failures: 1, Recent: []Cmd{{Summary: "Run the search tests", OK: false, AgeS: 20}, {Who: "keys", Summary: "Write README", OK: true, AgeS: 50}}},
		History: []Hist{
			{AgeS: 1, Kind: "ask", Text: "asked: Overwrite the README?", Unseen: true, Flash: true},
			{AgeS: 40, Kind: "note", Text: "search index built in 0.2 s", Unseen: true},
			{AgeS: 90, Kind: "failure", Who: "search", Text: "pytest failed (2 tests)", Unseen: true},
			{AgeS: 400, Kind: "plan_done", Text: "✓ Plan the commands"},
		},
		PreviousHistory: []Hist{{AgeS: 4000, Kind: "note", Text: "earlier: set up the repo"}},
	}
}

func opts(w, h int) Opts { return Opts{Width: w, Height: h, Spin: "⠋", S: NewStyles(DarkTheme())} }

func loadVM(t *testing.T, name string) *ViewModel {
	t.Helper()
	b, err := os.ReadFile("testdata/" + name + ".json")
	if err != nil {
		t.Fatal(err)
	}
	var vm ViewModel
	if err := json.Unmarshal(b, &vm); err != nil {
		t.Fatal(err)
	}
	return &vm
}

func checkFrame(t *testing.T, out string, w, h int) []string {
	t.Helper()
	lines := strings.Split(out, "\n")
	if len(lines) != h {
		t.Fatalf("%dx%d: got %d lines, want %d", w, h, len(lines), h)
	}
	for i, l := range lines {
		if lw := lipgloss.Width(l); lw != w {
			t.Errorf("%dx%d: line %d is %d cells wide: %q", w, h, i, lw, ansi.Strip(l))
		}
	}
	if os.Getenv("PREVIEW") != "" {
		fmt.Printf("---- %dx%d\n%s\n", w, h, out)
	}
	return lines
}

func plain(out string) string { return ansi.Strip(out) }

func TestBusyLayoutFits(t *testing.T) {
	for _, sz := range [][2]int{{84, 50}, {84, 40}, {60, 30}, {40, 20}, {40, 12}, {30, 8}, {120, 60}} {
		out := Render(busyVM(), opts(sz[0], sz[1]))
		checkFrame(t, out, sz[0], sz[1])
		p := plain(out)
		// never dropped: header, ask band, doing line, history header
		for _, want := range []string{"waiting on", "NEEDS YOU", "Wiring the", "HISTORY"} {
			if sz[0] <= 30 && want == "waiting on" {
				want = "you"
			}
			if !strings.Contains(p, want) {
				t.Errorf("%dx%d: missing %q\n%s", sz[0], sz[1], want, p)
			}
		}
	}
}

func TestBusyTallShowsEverything(t *testing.T) {
	p := plain(Render(busyVM(), opts(84, 60)))
	for _, want := range []string{
		"╭─ NOW", "goal", "▶ Wiring", "⧗ pytest -q tests/ · running 12s", "why", "next →",
		"◉ build", "62%", "31/50 files", "as of 2m ago", "eta ~3m",
		"WATCHING setup.log", "no output for 31s",
		"PLAN", "2/5", "✓ 2 done · last: Helper A", "? Ask about README",
		"INVESTIGATING", "Q Why do two tests flake?", "H a shared temp dir", "+ only fails", "− seen once",
		"AGENTS", "1 running", "2/4", "✗1", "└─✓ Implement keys",
		"NOTES", "◆ pytest goes", "▣ key histogram",
		"ACTIVITY", "18 calls", "✗ 1 failed",
		"• ", "search: pytest failed", "earlier conversation",
	} {
		if !strings.Contains(p, want) {
			t.Errorf("missing %q\n%s", want, p)
		}
	}
}

func TestShortDropsActivityFirst(t *testing.T) {
	p := plain(Render(busyVM(), opts(84, 30)))
	if strings.Contains(p, "ACTIVITY") {
		t.Errorf("activity should go first when short:\n%s", p)
	}
	if !strings.Contains(p, "NOW") && !strings.Contains(p, "▶ Wiring") {
		t.Errorf("situation missing:\n%s", p)
	}
}

func TestRecordedSessions(t *testing.T) {
	cases := map[string][]string{
		"feature":     {"✓ done", "songbook: add fuzzy search", "● plan", "AGENTS", "✓ 5 done", "HISTORY"},
		"setup":       {"✓ done", "100%", "1200/1200 MB", "WATCHING setup.log", "setup complete"},
		"videos":      {"NEEDS YOU", "my guess: it is a test stand-in", "next →", "29/29 videos"},
		"investigate": {"FINDING", "∴ lr jumping", "+ seeds 1,2", "− schedule", "▣ all metrics, 3 seeds"},
	}
	for name, wants := range cases {
		vm := loadVM(t, name)
		for _, sz := range [][2]int{{84, 50}, {84, 40}, {40, 20}} {
			out := Render(vm, opts(sz[0], sz[1]))
			checkFrame(t, out, sz[0], sz[1])
			if d := os.Getenv("PREVIEW_DIR"); d != "" {
				os.WriteFile(fmt.Sprintf("%s/%s-%dx%d.ansi", d, name, sz[0], sz[1]), []byte(out+"\n"), 0o644)
			}
			if sz[0] == 84 && sz[1] == 50 {
				p := plain(out)
				for _, want := range wants {
					if !strings.Contains(p, want) {
						t.Errorf("%s: missing %q\n%s", name, want, p)
					}
				}
			}
		}
	}
}

func TestScrollAndWrap(t *testing.T) {
	o := opts(84, 50)
	o.Scroll = 2
	p := plain(Render(busyVM(), o))
	if strings.Contains(p, "asked: Overwrite") || !strings.Contains(p, "↑ 2") {
		t.Errorf("scrolled history wrong:\n%s", p)
	}
	got := wrap("one two three four five six", 9, 2)
	if len(got) != 2 || !strings.HasSuffix(got[1], "…") {
		t.Errorf("wrap = %q", got)
	}
	for _, l := range got {
		if lipgloss.Width(l) > 9 {
			t.Errorf("wrap line too wide: %q", l)
		}
	}
	if ago(59) != "59s" || ago(61) != "1m" || ago(3700) != "1h01" {
		t.Error("ago")
	}
}

func TestThemeFile(t *testing.T) {
	f := t.TempDir() + "/theme.json"
	os.WriteFile(f, []byte(`{"accent":"#112233","fg":"bad"}`), 0o644)
	th, found := LoadTheme(f)
	if !found || th.Accent != rgb(0x112233) || th.FG != DarkTheme().FG {
		t.Errorf("theme = %+v", th)
	}
}

func layoutVM(show, hide []string) *ViewModel {
	vm := busyVM()
	vm.Layout = &Layout{Show: show, Hide: hide}
	vm.Custom = []Custom{
		{Key: "tests", Title: "tests", Lines: []string{"41/43 passing", "2 flaky in test_io"}, AgeS: ptr(12.0)},
		{Key: "spare", Title: "spare", Lines: []string{"only drawn when shown"}},
	}
	return vm
}

// order checks that each want appears, after the one before it
func order(t *testing.T, p string, wants ...string) {
	t.Helper()
	at := -1
	for _, want := range wants {
		i := strings.Index(p, want)
		if i < 0 {
			t.Errorf("missing %q\n%s", want, p)
			return
		}
		if i <= at {
			t.Errorf("%q out of order\n%s", want, p)
		}
		at = i
	}
}

func TestLayoutOrderFollowsShow(t *testing.T) {
	vm := layoutVM([]string{"agents", "tests", "nosuchpanel", "plan", "agents"}, nil)
	out := Render(vm, opts(84, 80))
	checkFrame(t, out, 84, 80)
	p := plain(out)
	order(t, p, "NEEDS YOU", "╭─ NOW", "62%", "AGENTS", "TESTS", "PLAN", "WATCHING", "INVESTIGATING", "NOTES", "ACTIVITY", "HISTORY")
	if strings.Count(p, "AGENTS") != 1 || strings.Contains(p, "SPARE") || strings.Contains(p, "NOSUCHPANEL") {
		t.Errorf("duplicate, unshown custom or unknown key drawn:\n%s", p)
	}
	// history stays last even when shown first
	p = plain(Render(layoutVM([]string{"history", "plan"}, nil), opts(84, 80)))
	order(t, p, "╭─ NOW", "PLAN", "WATCHING", "ACTIVITY", "HISTORY")
}

func TestLayoutHide(t *testing.T) {
	vm := layoutVM(nil, []string{"activity", "notes", "progress", "watch", "history"})
	for _, sz := range [][2]int{{84, 60}, {84, 30}, {40, 20}, {30, 8}} {
		out := Render(vm, opts(sz[0], sz[1]))
		checkFrame(t, out, sz[0], sz[1])
		p := plain(out)
		for _, gone := range []string{"ACTIVITY", "NOTES", "62%", "31/50", "WATCHING", "HISTORY", "earlier conversation"} {
			if strings.Contains(p, gone) {
				t.Errorf("%dx%d: hidden %q drawn\n%s", sz[0], sz[1], gone, p)
			}
		}
	}
	p := plain(Render(vm, opts(84, 60)))
	for _, want := range []string{"NEEDS YOU", "╭─ NOW", "◉ build", "PLAN", "AGENTS", "INVESTIGATING"} {
		if !strings.Contains(p, want) {
			t.Errorf("missing %q\n%s", want, p)
		}
	}
	// header, ask and NOW cannot be hidden
	vm = layoutVM(nil, []string{"header", "ask", "now"})
	p = plain(Render(vm, opts(84, 60)))
	for _, want := range []string{"waiting on you", "NEEDS YOU", "╭─ NOW"} {
		if !strings.Contains(p, want) {
			t.Errorf("missing %q\n%s", want, p)
		}
	}
}

func TestCustomPanel(t *testing.T) {
	out := Render(layoutVM([]string{"tests"}, nil), opts(84, 60))
	checkFrame(t, out, 84, 60)
	p := plain(out)
	order(t, p, "╭─ NOW", "╭─ TESTS", "41/43 passing", "2 flaky in test_io", "WATCHING")
	lines := strings.Split(p, "\n")
	for _, l := range lines {
		if strings.Contains(l, "TESTS") && !strings.HasSuffix(strings.TrimRight(l, " "), "12s ago ─╮") {
			t.Errorf("custom title line lacks its right-aligned age: %q", l)
		}
	}
}

func TestShownSurviveShortPane(t *testing.T) {
	for _, sz := range [][2]int{{84, 30}, {84, 24}, {60, 20}} {
		out := Render(layoutVM([]string{"activity", "tests"}, nil), opts(sz[0], sz[1]))
		checkFrame(t, out, sz[0], sz[1])
		p := plain(out)
		for _, want := range []string{"ACTIVITY", "18 calls", "TESTS", "41/43 passing", "Wiring the", "HISTORY"} {
			if !strings.Contains(p, want) {
				t.Errorf("%dx%d: shown %q dropped\n%s", sz[0], sz[1], want, p)
			}
		}
		for _, gone := range []string{"NOTES", "AGENTS"} {
			if strings.Contains(p, gone) {
				t.Errorf("%dx%d: unshown %q should drop first\n%s", sz[0], sz[1], gone, p)
			}
		}
	}
}

func TestAbsentLayoutKeepsDefault(t *testing.T) {
	for _, name := range []string{"feature", "setup", "videos", "investigate"} {
		vm := loadVM(t, name)
		if vm.Layout != nil || vm.Custom != nil {
			t.Fatalf("%s: old snapshot grew a layout", name)
		}
		for _, sz := range [][2]int{{84, 50}, {40, 20}} {
			want := Render(vm, opts(sz[0], sz[1]))
			vm.Layout = &Layout{}
			vm.Custom = []Custom{{Key: "x", Title: "x", Lines: []string{"unshown"}}}
			if got := Render(vm, opts(sz[0], sz[1])); got != want {
				t.Errorf("%s %dx%d: empty layout changed the frame", name, sz[0], sz[1])
			}
			vm.Layout, vm.Custom = nil, nil
		}
	}
	// and the default order itself
	p := plain(Render(busyVM(), opts(84, 80)))
	order(t, p, "╭─ NOW", "62%", "WATCHING", "PLAN", "INVESTIGATING", "AGENTS", "NOTES", "ACTIVITY", "HISTORY")
}

func TestLayoutFixture(t *testing.T) {
	vm := loadVM(t, "layout")
	if vm.Layout == nil || len(vm.Custom) != 2 {
		t.Fatalf("layout fixture not decoded: %+v %+v", vm.Layout, vm.Custom)
	}
	for _, sz := range [][2]int{{84, 50}, {84, 40}, {60, 24}, {40, 20}, {30, 8}} {
		out := Render(vm, opts(sz[0], sz[1]))
		checkFrame(t, out, sz[0], sz[1])
		if d := os.Getenv("PREVIEW_DIR"); d != "" {
			os.WriteFile(fmt.Sprintf("%s/layout-%dx%d.txt", d, sz[0], sz[1]), []byte(plain(out)+"\n"), 0o644)
		}
		p := plain(out)
		if strings.Contains(p, "ACTIVITY") || strings.Contains(p, "NOT SHOWN") {
			t.Errorf("%dx%d: hidden or unshown panel drawn\n%s", sz[0], sz[1], p)
		}
		if sz[1] >= 24 {
			order(t, p, "NEEDS YOU", "NOW", "TESTS", "41/43 passing", "PLAN", "HISTORY")
		}
	}
}

func TestCustomPanelMarks(t *testing.T) {
	g, text := itemMark("[x] 41/43 passing", true, NewStyles(DarkTheme()))
	if !strings.Contains(g, "✓") || text != "41/43 passing" {
		t.Fatalf("got %q %q", g, text)
	}
	if g, _ := itemMark("[!] flaky", true, NewStyles(DarkTheme())); !strings.Contains(g, "■") {
		t.Fatalf("got %q", g)
	}
	if g, text := itemMark("plain", false, NewStyles(DarkTheme())); g != "" || text != "plain" {
		t.Fatalf("got %q %q", g, text)
	}
}
