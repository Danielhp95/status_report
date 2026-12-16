// agent-status-view-go: the agent-status pane in Bubble Tea + Lip Gloss + Bubbles.
// It never re-derives anything: `agent-status snapshot SESSION` prints the view
// model as one line of JSON, and this program lays it out.
//
//	agent-status-view-go [SESSION]   (the most recently touched session when omitted)
//	keys: j/k or ↓/↑ scroll the history, g top, r reload, q/esc/ctrl-c quit
package main

import (
	"encoding/json"
	"fmt"
	"math"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strconv"
	"sync"
	"time"

	"charm.land/bubbles/v2/spinner"
	tea "charm.land/bubbletea/v2"
	"github.com/charmbracelet/colorprofile"
	"github.com/charmbracelet/harmonica"
	"github.com/fsnotify/fsnotify"
)

var safeName = regexp.MustCompile(`^[A-Za-z0-9_.-]{1,128}$`)

func validSession(s string) bool { return safeName.MatchString(s) && s != "." && s != ".." }

func stateDir() string {
	if d := os.Getenv("AGENT_STATUS_DIR"); d != "" {
		return d
	}
	if d := os.Getenv("XDG_STATE_HOME"); d != "" {
		return filepath.Join(d, "agent-status")
	}
	home := os.Getenv("HOME")
	if home == "" {
		home = "/tmp"
	}
	return filepath.Join(home, ".local", "state", "agent-status")
}

// latestSession: the session whose directory, or anything directly in it, changed last.
func latestSession(root string) string {
	ents, _ := os.ReadDir(root)
	best, bestT := "", time.Time{}
	for _, e := range ents {
		if !e.IsDir() || !validSession(e.Name()) {
			continue
		}
		dir := filepath.Join(root, e.Name())
		t := time.Time{}
		if fi, err := os.Stat(dir); err == nil {
			t = fi.ModTime()
		}
		inner, _ := os.ReadDir(dir)
		for _, f := range inner {
			if fi, err := f.Info(); err == nil && fi.ModTime().After(t) {
				t = fi.ModTime()
			}
		}
		if best == "" || t.After(bestT) {
			best, bestT = e.Name(), t
		}
	}
	return best
}

func findBin() string {
	if b := os.Getenv("AGENT_STATUS_BIN"); b != "" {
		return b
	}
	if exe, err := os.Executable(); err == nil {
		if real, err := filepath.EvalSymlinks(exe); err == nil {
			exe = real
		}
		sib := filepath.Join(filepath.Dir(exe), "agent-status")
		if fi, err := os.Stat(sib); err == nil && !fi.IsDir() {
			return sib
		}
	}
	if p, err := exec.LookPath("agent-status"); err == nil {
		return p
	}
	return "agent-status"
}

// ---------- messages ----------

type filesMsg struct{}
type tickMsg time.Time
type snapMsg struct {
	seq     int
	session string
	vm      *ViewModel
	err     error
}
type seenMsg struct{}

// ---------- the file watcher ----------

// watcher forwards changes to events.jsonl / meta.json, debounced ~40 ms.
type watcher struct {
	mu    sync.Mutex
	fw    *fsnotify.Watcher
	dir   string
	timer *time.Timer
	send  func(tea.Msg)
}

func newWatcher() *watcher {
	fw, err := fsnotify.NewWatcher()
	if err != nil {
		return &watcher{} // the 1 s re-snapshot still keeps the view current
	}
	w := &watcher{fw: fw}
	go w.loop()
	return w
}

func (w *watcher) watch(dir string) {
	if w.fw == nil {
		return
	}
	w.mu.Lock()
	defer w.mu.Unlock()
	if w.dir != "" {
		_ = w.fw.Remove(w.dir)
	}
	w.dir = dir
	_ = w.fw.Add(dir)
}

func (w *watcher) loop() {
	for {
		select {
		case ev, ok := <-w.fw.Events:
			if !ok {
				return
			}
			if b := filepath.Base(ev.Name); b == "events.jsonl" || b == "meta.json" {
				w.poke()
			}
		case _, ok := <-w.fw.Errors:
			if !ok {
				return
			}
			w.poke()
		}
	}
}

func (w *watcher) poke() {
	w.mu.Lock()
	defer w.mu.Unlock()
	if w.timer != nil {
		w.timer.Stop()
	}
	w.timer = time.AfterFunc(40*time.Millisecond, func() {
		w.mu.Lock()
		send := w.send
		w.mu.Unlock()
		if send != nil {
			send(filesMsg{})
		}
	})
}

// ---------- the Bubble Tea model ----------

type model struct {
	root, session, bin string
	styles             Styles
	themeFound         bool
	w                  *watcher

	vm       *ViewModel
	err      error
	seq      int
	inflight bool
	again    bool // a change arrived while a snapshot ran

	width, height int
	scroll        int
	seenAt        float64
	lastBeat      time.Time

	spin     spinner.Model
	spinning bool

	// the progress bar's fraction, eased toward the posted one on a spring
	spring             harmonica.Spring
	shown, vel, target float64
	barSet, easing     bool
}

type frameMsg struct{}

const fps = 60

func frame() tea.Cmd {
	return tea.Tick(time.Second/fps, func(time.Time) tea.Msg { return frameMsg{} })
}

func newModel(root, session, bin string) *model {
	t, found := LoadTheme(themePath())
	st := NewStyles(t)
	sp := spinner.New(spinner.WithSpinner(spinner.Spinner{
		Frames: spinner.MiniDot.Frames,
		FPS:    100 * time.Millisecond,
	}))
	return &model{
		root: root, session: session, bin: bin,
		styles: st, themeFound: found,
		spin:   sp,
		spring: harmonica.NewSpring(harmonica.FPS(fps), 7.0, 1.0),
	}
}

func (m *model) dir() string { return filepath.Join(m.root, m.session) }

func (m *model) Init() tea.Cmd {
	m.w.watch(m.dir())
	m.beat()
	cmds := []tea.Cmd{m.snapshot(), tick()}
	if !m.themeFound {
		cmds = append(cmds, tea.RequestBackgroundColor)
	}
	return tea.Batch(cmds...)
}

func tick() tea.Cmd {
	return tea.Tick(time.Second, func(t time.Time) tea.Msg { return tickMsg(t) })
}

// beat touches view.alive (the hooks only remind the agent when a view is alive).
func (m *model) beat() {
	if time.Since(m.lastBeat) < 2*time.Second {
		return
	}
	m.lastBeat = time.Now()
	_ = os.MkdirAll(m.dir(), 0o755)
	if f, err := os.Create(filepath.Join(m.dir(), "view.alive")); err == nil {
		_ = f.Close()
	}
}

func (m *model) snapshot() tea.Cmd {
	if m.inflight {
		m.again = true
		return nil
	}
	m.inflight = true
	m.seq++
	seq, bin, sess, seen, root := m.seq, m.bin, m.session, m.seenAt, m.root
	return func() tea.Msg {
		args := []string{"snapshot", sess}
		if seen > 0 {
			args = append(args, "--seen-at", strconv.FormatFloat(seen, 'f', 3, 64))
		}
		cmd := exec.Command(bin, args...)
		cmd.Env = append(os.Environ(), "AGENT_STATUS_DIR="+root)
		out, err := cmd.Output()
		if err != nil {
			if ee, ok := err.(*exec.ExitError); ok && len(ee.Stderr) > 0 {
				err = fmt.Errorf("%s", string(ee.Stderr))
			}
			return snapMsg{seq: seq, session: sess, err: err}
		}
		var vm ViewModel
		if err := json.Unmarshal(out, &vm); err != nil {
			return snapMsg{seq: seq, session: sess, err: err}
		}
		return snapMsg{seq: seq, session: sess, vm: &vm}
	}
}

func (m *model) markSeen() tea.Cmd {
	m.seenAt = float64(time.Now().UnixNano()) / 1e9
	bin, sess, root := m.bin, m.session, m.root
	return func() tea.Msg {
		cmd := exec.Command(bin, "seen", sess)
		cmd.Env = append(os.Environ(), "AGENT_STATUS_DIR="+root)
		_ = cmd.Run()
		return seenMsg{}
	}
}

// follow /clear: meta.json's "next" names the conversation now in the main pane.
func (m *model) follow() bool {
	b, err := os.ReadFile(filepath.Join(m.dir(), "meta.json"))
	if err != nil {
		return false
	}
	var meta map[string]any
	if json.Unmarshal(b, &meta) != nil {
		return false
	}
	next, _ := meta["next"].(string)
	if next == "" || next == m.session || !validSession(next) {
		return false
	}
	if fi, err := os.Stat(filepath.Join(m.root, next)); err != nil || !fi.IsDir() {
		return false
	}
	m.session = next
	m.scroll = 0
	m.seenAt = 0
	m.vm = nil
	m.w.watch(m.dir())
	m.lastBeat = time.Time{}
	m.beat()
	return true
}

func (m *model) animating() bool {
	if m.vm == nil {
		return false
	}
	if m.vm.Header.Alive {
		return true
	}
	for _, h := range m.vm.History {
		if h.Flash {
			return true
		}
	}
	return false
}

func (m *model) historyLen() int {
	if m.vm == nil {
		return 0
	}
	n := len(m.vm.History)
	if len(m.vm.PreviousHistory) > 0 {
		n += 1 + len(m.vm.PreviousHistory)
	}
	return n
}

func (m *model) Update(msg tea.Msg) (tea.Model, tea.Cmd) {
	switch msg := msg.(type) {
	case tea.WindowSizeMsg:
		m.width, m.height = msg.Width, msg.Height
	case tea.BackgroundColorMsg:
		if !m.themeFound && !msg.IsDark() {
			m.styles = NewStyles(LightTheme())
		}
	case tea.KeyPressMsg:
		switch msg.String() {
		case "q", "esc", "ctrl+c":
			return m, tea.Quit
		case "j", "down":
			m.scroll = mini(m.scroll+1, maxi(m.historyLen()-1, 0))
		case "k", "up":
			m.scroll = maxi(m.scroll-1, 0)
		case "g", "home":
			m.scroll = 0
		case "r":
			m.styles = NewStyles(func() Theme { t, _ := LoadTheme(themePath()); return t }())
			return m, m.snapshot()
		}
	case tea.FocusMsg:
		return m, m.markSeen()
	case seenMsg, filesMsg:
		if m.follow() {
			m.inflight = false
		}
		return m, m.snapshot()
	case tickMsg:
		m.beat()
		m.follow()
		return m, tea.Batch(tick(), m.snapshot())
	case snapMsg:
		m.inflight = false
		var cmds []tea.Cmd
		if m.again {
			m.again = false
			cmds = append(cmds, m.snapshot())
		}
		if msg.session != m.session {
			return m, tea.Batch(cmds...)
		}
		m.err = msg.err
		if msg.vm != nil {
			m.vm = msg.vm
			if p := m.vm.Progress; p != nil && p.Frac != nil {
				if !m.barSet {
					// the first frame shows the number as it is; only changes glide
					m.shown, m.target, m.vel, m.barSet = *p.Frac, *p.Frac, 0, true
				} else if *p.Frac != m.target {
					m.target = *p.Frac
					if !m.easing {
						m.easing = true
						cmds = append(cmds, frame())
					}
				}
			}
			if m.scroll > 0 {
				m.scroll = mini(m.scroll, maxi(m.historyLen()-1, 0))
			}
		}
		if m.animating() && !m.spinning {
			m.spinning = true
			cmds = append(cmds, m.spin.Tick)
		}
		return m, tea.Batch(cmds...)
	case spinner.TickMsg:
		if !m.animating() {
			m.spinning = false
			return m, nil
		}
		var cmd tea.Cmd
		m.spin, cmd = m.spin.Update(msg)
		return m, cmd
	case frameMsg:
		m.shown, m.vel = m.spring.Update(m.shown, m.vel, m.target)
		if math.Abs(m.shown-m.target) < 0.0005 && math.Abs(m.vel) < 0.001 {
			m.shown, m.vel, m.easing = m.target, 0, false
			return m, nil
		}
		return m, frame()
	}
	return m, nil
}

func (m *model) View() tea.View {
	var content string
	switch {
	case m.width == 0:
		content = ""
	case m.vm == nil && m.err != nil:
		content = m.styles.Error.Render(cut("agent-status-view-go: "+clean(m.err.Error()), m.width))
	case m.vm == nil:
		content = m.styles.Dim.Render(cut("loading "+m.session+"…", m.width))
	default:
		shown := m.shown
		o := Opts{Width: m.width, Height: m.height, Scroll: m.scroll, S: m.styles, Spin: m.spin.View()}
		if m.easing {
			o.Shown = &shown
		}
		content = Render(m.vm, o)
	}
	v := tea.NewView(content)
	v.AltScreen = true
	v.ReportFocus = true
	v.WindowTitle = "agent-status"
	return v
}

func main() {
	var arg string
	if len(os.Args) > 1 {
		arg = os.Args[1]
	}
	if arg == "-h" || arg == "--help" {
		fmt.Println("usage: agent-status-view-go [SESSION]   (the latest session when omitted)\nkeys: j/k scroll history, g top, r reload, q quit")
		return
	}
	root := stateDir()
	session := arg
	if session == "" {
		session = latestSession(root)
	}
	if session == "" {
		fmt.Fprintln(os.Stderr, "agent-status-view-go: no sessions yet")
		os.Exit(1)
	}
	if !validSession(session) {
		fmt.Fprintf(os.Stderr, "agent-status-view-go: bad session id %q\n", session)
		os.Exit(2)
	}
	_ = os.MkdirAll(filepath.Join(root, session), 0o755)
	m := newModel(root, session, findBin())
	m.w = newWatcher()
	var popts []tea.ProgramOption
	if os.Getenv("NO_COLOR") == "" {
		// like the Rust view: 24-bit colour (tmux without COLORTERM would get 256)
		popts = append(popts, tea.WithColorProfile(colorprofile.TrueColor))
	}
	p := tea.NewProgram(m, popts...)
	m.w.mu.Lock()
	m.w.send = p.Send
	m.w.mu.Unlock()
	if _, err := p.Run(); err != nil {
		fmt.Fprintln(os.Stderr, "agent-status-view-go:", err)
		os.Exit(1)
	}
}
