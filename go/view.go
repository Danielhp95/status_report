package main

// Layout: the view model in the Charm visual language. A status pill on top, the
// ask band (the one loud thing), then rounded cards: NOW (situation, phase,
// progress), WATCHING, PLAN, INVESTIGATING, AGENTS, NOTES, ACTIVITY, and HISTORY
// filling the rest. When the cards don't fit, the same sections are drawn as
// compact titled blocks; when even those don't fit, the least important shrink,
// then go (activity, then notes, then agents/plan detail), as in the Rust view.
// The user's layout (vm.Layout) moves named sections and custom panels up under
// NOW and makes them the last to go, or hides sections; see buildSections.

import (
	"fmt"
	"math"
	"path/filepath"
	"sort"
	"strings"
	"unicode"

	"charm.land/bubbles/v2/progress"
	"charm.land/lipgloss/v2"
	"github.com/charmbracelet/x/ansi"
)

// Opts is what the layout needs beyond the view model.
type Opts struct {
	Width, Height int
	Scroll        int
	Spin          string   // the spinner's current frame
	Shown         *float64 // the progress bar's animated fraction; nil = the model's
	S             Styles
}

// ---------- text helpers ----------

func clean(s string) string {
	var b strings.Builder
	for _, r := range s {
		switch {
		case r == '\t' || r == '\n' || r == '\r':
			b.WriteRune(' ')
		case unicode.IsControl(r):
		default:
			b.WriteRune(r)
		}
	}
	return b.String()
}

func wid(s string) int { return lipgloss.Width(s) }

// cut trims a (styled) line to w cells, ending in … when cut.
func cut(s string, w int) string {
	if w <= 0 {
		return ""
	}
	if wid(s) <= w {
		return s
	}
	return ansi.Truncate(s, w, "…")
}

// pad cuts or right-pads a line to exactly w cells.
func pad(s string, w int) string {
	s = cut(s, w)
	if n := w - wid(s); n > 0 {
		s += strings.Repeat(" ", n)
	}
	return s
}

// wrap word-wraps plain text into at most max lines of w cells (the last cut with …).
func wrap(text string, w, max int) []string {
	w = maxi(w, 4)
	var lines []string
	cur := ""
	for _, word := range strings.Fields(clean(text)) {
		ww := wid(word)
		switch {
		case cur == "" && ww <= w:
			cur = word
		case cur == "":
			piece := ""
			for _, r := range word {
				if wid(piece)+wid(string(r)) > w {
					lines = append(lines, piece)
					piece = ""
				}
				piece += string(r)
			}
			cur = piece
		case wid(cur)+1+ww <= w:
			cur += " " + word
		default:
			lines = append(lines, cur)
			if ww <= w {
				cur = word
			} else {
				cur = ansi.Truncate(word, w, "")
			}
		}
	}
	if cur != "" {
		lines = append(lines, cur)
	}
	if len(lines) > max {
		lines = lines[:max]
		l := lines[max-1]
		if wid(l)+1 > w {
			l = ansi.Truncate(l, w-1, "")
		}
		lines[max-1] = l + "…"
	}
	return lines
}

// wrapHanging wraps with a first line of first cells and the rest of rest cells.
func wrapHanging(text string, first, rest, max int) []string {
	words := strings.Fields(clean(text))
	if first == rest || len(words) == 0 || wid(words[0]) > first {
		return wrap(text, rest, max)
	}
	head, used := words[0], 1
	for used < len(words) && wid(head)+1+wid(words[used]) <= first {
		head += " " + words[used]
		used++
	}
	if used == len(words) || max <= 1 {
		if used < len(words) {
			return wrap(text, first, 1)
		}
		return []string{head}
	}
	return append([]string{head}, wrap(strings.Join(words[used:], " "), rest, max-1)...)
}

// labelled: a label, then text wrapped beside it, continuation lines under the text.
func labelled(label string, text string, st lipgloss.Style, w, max int) []string {
	lw := wid(label)
	body := wrap(text, maxi(w-lw, 4), max)
	out := make([]string, 0, len(body))
	for i, t := range body {
		head := label
		if i > 0 {
			head = strings.Repeat(" ", lw)
		}
		out = append(out, cut(head+st.Render(t), w))
	}
	return out
}

func ago(secs float64) string {
	s := int64(math.Max(secs, 0))
	switch {
	case s < 60:
		return fmt.Sprintf("%ds", s)
	case s < 3600:
		return fmt.Sprintf("%dm", s/60)
	case s < 86400:
		return fmt.Sprintf("%dh%02d", s/3600, (s%3600)/60)
	default:
		return fmt.Sprintf("%dd", s/86400)
	}
}

func fmtNum(x float64) string {
	if x == math.Trunc(x) && math.Abs(x) < 1e15 {
		return fmt.Sprintf("%d", int64(x))
	}
	return fmt.Sprintf("%.1f", x)
}

var sparkRunes = []rune("▁▂▃▄▅▆▇█")

func sparkline(vals []float64) string {
	mx := 0.0
	for _, v := range vals {
		mx = math.Max(mx, v)
	}
	var b strings.Builder
	for _, v := range vals {
		if mx <= 0 || v <= 0 {
			b.WriteRune(' ')
			continue
		}
		b.WriteRune(sparkRunes[mini(int(math.Round(v/mx*7)), 7)])
	}
	return b.String()
}

func maxi(a, b int) int {
	if a > b {
		return a
	}
	return b
}

func mini(a, b int) int {
	if a < b {
		return a
	}
	return b
}

func str(p *string) string {
	if p == nil {
		return ""
	}
	return *p
}

// ---------- sections ----------

type section struct {
	title  string
	extra  string // styled, right side of the title
	warn   bool   // frame in gold (a stalled log: a colour, not a shout)
	lines  []string
	min    int // lines kept when space is short
	keep   int // lower goes first; >= 200 never goes
	fill   bool
	attach bool  // drawn inside the previous card, under a divider
	bare   bool  // never framed (header, ask band)
	prio   []int // per line: shrinking drops the lowest first (else from the bottom)
	hard   int   // lines kept in an emergency (0: may go, unless keep >= 240)
}

// shrink cuts a section to n lines: by priority when it has them, else from the
// bottom with a "… N more" line (when there is room for one).
func (x *section) shrink(n int) {
	if n >= len(x.lines) {
		return
	}
	if x.prio != nil {
		for len(x.lines) > n {
			drop := len(x.lines) - 1
			for i := len(x.lines) - 1; i >= 0; i-- {
				if x.prio[i] < x.prio[drop] {
					drop = i
				}
			}
			x.lines = append(x.lines[:drop], x.lines[drop+1:]...)
			x.prio = append(x.prio[:drop], x.prio[drop+1:]...)
		}
		return
	}
	hidden := len(x.lines) - n
	if n >= 2 {
		x.lines = append(x.lines[:n-1], fmt.Sprintf("\x00more %d", hidden+1))
	} else {
		x.lines = x.lines[:n]
	}
}

func headerLine(vm *ViewModel, o Opts) string {
	s, w := o.S, o.Width
	t := s.T
	var glyph, word string
	var pill lipgloss.Style
	switch vm.Header.State {
	case "working":
		glyph, word, pill = "▶", "working", s.Pill(t.Accent, true)
		if vm.Header.Alive && o.Spin != "" {
			glyph = o.Spin
		}
	case "waiting":
		glyph, word, pill = "…", "waiting", s.Pill(t.Gold, false)
	case "waiting_on_you":
		glyph, word, pill = "?", "waiting on you", s.Pill(t.Gold, true)
	case "your_turn":
		glyph, word, pill = "◇", "your turn", s.Pill(t.FG, true)
	case "blocked":
		glyph, word, pill = "■", "blocked", s.Pill(t.Error, true)
	case "done":
		glyph, word, pill = "✓", "done", s.Pill(t.Sage, false)
	case "failed":
		glyph, word, pill = "✗", "failed", s.Pill(t.Error, true)
	default:
		glyph, word, pill = "·", vm.Header.State, s.Pill(t.Dim, false)
	}
	if w < 34 && word == "waiting on you" {
		word = "you"
	}
	left := pill.Render(" "+glyph+" "+word+" ") + "  " + s.Bold.Render(clean(vm.Title))
	if vm.Header.ElapsedS != nil {
		left += s.Dim.Render(" · " + ago(*vm.Header.ElapsedS))
	}
	var right string
	switch {
	case vm.Header.QuietS != nil:
		right = s.Gold.Render("quiet " + ago(*vm.Header.QuietS))
	case vm.Header.LastPostAgeS != nil:
		right = s.Dim.Render("posted " + ago(*vm.Header.LastPostAgeS) + " ago")
		if w < 46 {
			right = s.Dim.Render("↑" + ago(*vm.Header.LastPostAgeS))
		}
	default:
		right = s.Dim.Render("no status yet")
	}
	rw := wid(right)
	if w <= rw+12 {
		return cut(left, w)
	}
	left = cut(left, w-rw-1)
	return left + strings.Repeat(" ", w-wid(left)-rw) + right
}

func askBand(vm *ViewModel, o Opts) *section {
	if vm.Ask == nil {
		return nil
	}
	s, w := o.S, o.Width
	chip := lipgloss.NewStyle().Foreground(s.T.Gold).Background(s.T.BG).Bold(true).Render(" ? NEEDS YOU ")
	cw := wid(chip)
	var lines []string
	band := func(content string) string {
		// the band is the full width in gold; content already styled on gold
		return s.LoudSoft.Render(" ") + content + s.LoudSoft.Render(strings.Repeat(" ", maxi(w-1-wid(content), 0)))
	}
	// wide: the question beside the chip; narrow: under it, two columns in
	indent := cw + 1
	if w < 60 {
		indent = 2
	}
	q := wrapHanging(vm.Ask.Question, maxi(w-cw-3, 8), maxi(w-indent-2, 8), 3)
	for i, l := range q {
		head := chip + s.Loud.Render(" ")
		if i > 0 {
			head = s.Loud.Render(strings.Repeat(" ", indent))
		}
		lines = append(lines, cut(band(head+s.Loud.Render(l)), w))
	}
	var tail []string
	if g := str(vm.Ask.Guess); g != "" {
		tail = append(tail, "my guess: "+clean(g))
	}
	if d := str(vm.Ask.Default); d != "" {
		tail = append(tail, "if no answer: "+clean(d))
	}
	if len(tail) > 0 {
		for _, l := range wrap(strings.Join(tail, " · "), maxi(w-indent-2, 8), 2) {
			lines = append(lines, cut(band(s.LoudSoft.Render(strings.Repeat(" ", indent)+l)), w))
		}
	}
	prio := make([]int, len(lines))
	for i := range prio {
		prio[i] = 5
		if i == 0 {
			prio[i] = 9
		} else if i >= len(q) {
			prio[i] = 3
		}
	}
	return &section{lines: lines, prio: prio, min: len(lines), hard: 1, keep: 250, bare: true}
}

func situation(vm *ViewModel, iw int, s Styles) *section {
	var lines []string
	var prio []int
	// add appends lines; the first gets p0, continuations pc (shrinking drops the
	// lowest first, so the doing line outlives the goal, which outlives the why)
	add := func(ls []string, p0, pc int) {
		for i, l := range ls {
			lines = append(lines, l)
			if i == 0 {
				prio = append(prio, p0)
			} else {
				prio = append(prio, pc)
			}
		}
	}
	if g := str(vm.Goal); g != "" {
		add(labelled(s.Dim.Render("goal "), g, s.FG, iw, 2), 6, 2)
	}
	if vm.Doing != nil {
		var glyph string
		switch vm.Header.State {
		case "done":
			glyph = s.Sage.Bold(true).Render("✓ ")
		case "failed":
			glyph = s.ErrorB.Render("✗ ")
		case "blocked":
			glyph = s.ErrorB.Render("■ ")
		default:
			glyph = s.AccentB.Render("▶ ")
		}
		st := s.Bold
		if !vm.Doing.Posted {
			st = s.FG
		}
		add(labelled(glyph, vm.Doing.Text, st, iw, 2), 9, 5)
	}
	who := func(c *Cmd) string {
		if c.Who == "" {
			return ""
		}
		return c.Who + ": "
	}
	if c := vm.Running; c != nil {
		add([]string{cut(s.Accent.Render("  ⧗ ")+s.FG.Render(clean(who(c)+c.Summary))+s.Accent.Render(" · running "+ago(c.AgeS)), iw)}, 7, 7)
	} else if c := vm.Latest; c != nil {
		g, st := "  ↳ ", s.Dim
		if !c.OK {
			g, st = "  ✗ ", s.Error
		}
		add([]string{cut(st.Render(g+clean(who(c)+c.Summary))+s.Dim.Render(" · "+ago(c.AgeS)), iw)}, 4, 4)
	}
	if why := str(vm.Why); why != "" {
		add(labelled(s.Dim.Render("  why "), why, s.Dim, iw, 2), 2, 0)
	}
	if c := str(vm.Confidence); c != "" {
		add(labelled(s.Dim.Render("  sure? "), c, s.Dim, iw, 1), 1, 0)
	}
	if n := str(vm.Next); n != "" {
		add(labelled(s.Accent.Render("  next → "), n, s.FG, iw, 2), 3, 1)
	}
	if h := str(vm.Hint); h != "" && len(lines) == 0 {
		add([]string{s.Dim.Italic(true).Render(cut(h, iw))}, 9, 9)
	}
	if len(lines) == 0 {
		add([]string{s.Dim.Render("…")}, 9, 9)
	}
	return &section{title: "NOW", lines: lines, prio: prio, min: mini(len(lines), 3), hard: 1, keep: 240}
}

func phaseSection(vm *ViewModel, iw int, s Styles) *section {
	p := vm.Phase
	if p == nil || len(p.Steps) == 0 {
		return nil
	}
	cur := -1
	if p.Current != nil {
		cur = *p.Current
	}
	var parts []string
	for i, step := range p.Steps {
		if i > 0 {
			conn := s.Faint.Render(" ━ ")
			if p.AllDone || i <= cur {
				conn = s.Sage.Faint(true).Render(" ━ ")
			}
			parts = append(parts, conn)
		}
		switch {
		case p.AllDone || i < cur:
			parts = append(parts, s.Sage.Render("● ")+s.Dim.Render(clean(step)))
		case i == cur:
			parts = append(parts, s.AccentB.Render("◉ "+clean(step)))
		default:
			parts = append(parts, s.Faint.Render("○ ")+s.Dim.Render(clean(step)))
		}
	}
	line := strings.Join(parts, "")
	if wid(line) > iw {
		c := mini(maxi(cur, 0), len(p.Steps)-1)
		line = s.Dim.Render(fmt.Sprintf("phase %d/%d ", c+1, len(p.Steps))) + s.AccentB.Render(clean(p.Steps[c]))
	}
	return &section{lines: []string{cut(line, iw)}, min: 1, keep: 200, attach: true}
}

func progressSection(vm *ViewModel, o Opts, iw int) *section {
	p := vm.Progress
	if p == nil {
		return nil
	}
	s := o.S
	var lines []string
	if p.Total != nil && p.Frac != nil {
		label := " " + s.Bold.Render(fmt.Sprintf("%3.0f%%", *p.Frac*100)) +
			s.FG.Render(fmt.Sprintf("  %s/%s %s", fmtNum(p.Done), fmtNum(*p.Total), clean(p.Unit)))
		if p.StaleS != nil {
			label += s.Gold.Render(" · as of " + ago(*p.StaleS) + " ago")
		}
		if p.Live {
			label += s.Dim.Render(" · live")
		}
		bw := iw - wid(label)
		if bw < 8 {
			// too narrow for bar and label on one line: bar above, label under
			bw = iw
			lines = append(lines, bar(o, bw, *p.Frac), cut(strings.TrimPrefix(label, " "), iw))
		} else {
			lines = append(lines, bar(o, bw, *p.Frac)+label)
		}
	} else {
		lines = append(lines, cut(s.Accent.Render("▸ ")+s.FG.Render(fmtNum(p.Done)+" "+clean(p.Unit)), iw))
	}
	var info []string
	if e := str(p.Eta); e != "" {
		info = append(info, s.Dim.Render("eta ")+s.Bold.Render(clean(e)))
	}
	if r := str(p.Rate); r != "" {
		info = append(info, s.Dim.Render("rate ")+s.FG.Render(clean(r)))
	}
	if len(p.Spark) > 0 {
		info = append(info, s.Accent.Render(sparkline(p.Spark)))
	}
	if len(info) > 0 {
		lines = append(lines, cut(strings.Join(info, s.Faint.Render("  ·  ")), iw))
	}
	return &section{lines: lines, min: len(lines), keep: 220, attach: true}
}

// bar draws the progress with Bubbles' progress model (its own spring animation
// gives the shown fraction; the layout only gets it).
func bar(o Opts, w int, frac float64) string {
	t := o.S.T
	c := t.Accent
	if frac >= 1 {
		c = t.Sage // complete: calm, not accent
	}
	pm := progress.New(
		progress.WithColors(mix(c, t.BG, 0.55), c),
		progress.WithScaled(true),
		progress.WithoutPercentage(),
		progress.WithWidth(w),
	)
	pm.EmptyColor = mix(t.Dim, t.BG, 0.55)
	shown := frac
	if o.Shown != nil {
		shown = *o.Shown
	}
	return pm.ViewAs(shown)
}

func watchSection(vm *ViewModel, iw int, s Styles) *section {
	wt := vm.Watch
	if wt == nil {
		return nil
	}
	name := filepath.Base(wt.Path)
	var extra string
	switch {
	case wt.AgeS == nil:
		extra = s.Error.Render("not found")
	case wt.Stalled:
		extra = s.Gold.Render("no output for " + ago(*wt.AgeS))
	default:
		extra = s.Dim.Render(ago(*wt.AgeS) + " ago")
	}
	var lines []string
	for _, l := range wt.Lines {
		lines = append(lines, cut(s.Dim.Render(clean(l)), iw))
	}
	if len(lines) == 0 {
		lines = append(lines, s.Faint.Render("(empty)"))
	}
	return &section{title: "WATCHING " + clean(name), extra: extra, warn: wt.Stalled, lines: lines, min: 1, keep: 210}
}

func planSection(vm *ViewModel, iw int, s Styles) *section {
	p := vm.Plan
	if p == nil || len(p.Items) == 0 {
		return nil
	}
	title := "PLAN"
	if p.FromTodos {
		title = "PLAN · todos"
	}
	var lines []string
	var last string
	for _, it := range p.Items {
		if it.Mark == "done" {
			last = it.Text
		}
	}
	if p.Done > 0 {
		text := clean(last)
		if p.Done > 1 {
			text = fmt.Sprintf("%d done · last: %s", p.Done, clean(last))
		}
		lines = append(lines, cut(s.Sage.Render("✓ ")+s.Dim.Render(text), iw))
	}
	for _, it := range p.Items {
		var g, ts lipgloss.Style
		glyph, max := "○ ", 1
		switch it.Mark {
		case "done":
			continue
		case "doing":
			glyph, g, ts, max = "▶ ", s.AccentB, s.Bold, 2
		case "blocked":
			glyph, g, ts = "■ ", s.Error, s.FG
		case "waiting":
			glyph, g, ts = "? ", s.GoldB, s.Gold
		case "failed":
			glyph, g, ts = "✗ ", s.Error, s.FG
		default:
			g, ts = s.Faint, s.FG
		}
		lines = append(lines, labelled(g.Render(glyph), it.Text, ts, iw, max)...)
	}
	extra := s.Dim.Render(fmt.Sprintf("%d/%d", p.Done, p.Total))
	return &section{title: title, extra: extra, lines: lines, min: mini(len(lines), 3), keep: 180}
}

func investigationSection(vm *ViewModel, iw int, s Styles) *section {
	inv := vm.Investigation
	if inv == nil {
		return nil
	}
	var lines []string
	if q := str(inv.Question); q != "" {
		lines = append(lines, labelled(s.AccentB.Render("Q "), q, s.Bold, iw, 3)...)
	}
	if h := str(inv.Hypothesis); h != "" {
		label := "H "
		if inv.Finding {
			label = "∴ "
		}
		lines = append(lines, labelled(s.GoldB.Render(label), h, s.FG, iw, 3)...)
		if c := str(inv.Confidence); c != "" {
			lines = append(lines, labelled(s.Dim.Render("  sure? "), c, s.Dim, iw, 2)...)
		}
	}
	for _, e := range inv.Evidence {
		g := s.Dim.Render("· ")
		switch e.Mark {
		case "for":
			g = s.Sage.Render("+ ")
		case "against":
			g = s.Error.Render("− ")
		}
		lines = append(lines, labelled(g, e.Text, s.FG, iw, 2)...)
	}
	title := "INVESTIGATING"
	if inv.Finding {
		title = "FINDING"
	}
	return &section{title: title, lines: lines, min: mini(len(lines), 3), keep: 190}
}

func agentsSection(vm *ViewModel, iw int, s Styles) *section {
	if len(vm.Agents) == 0 {
		return nil
	}
	var running, finished []AgentRow
	for _, a := range vm.Agents {
		if a.Running {
			running = append(running, a)
		} else {
			finished = append(finished, a)
		}
	}
	total := len(running) + mini(len(finished), 3)
	if len(finished) > 3 {
		total++
	}
	shown := 0
	branch := func() (string, bool) {
		shown++
		if shown == total {
			return "└─", true
		}
		return "├─", false
	}
	var lines []string
	for _, a := range running {
		br, last := branch()
		glyph := s.Accent.Render("▶ ")
		if a.State == "waiting" {
			glyph = s.GoldB.Render("? ")
		}
		var tl strings.Builder
		for _, on := range a.Timeline {
			if on {
				tl.WriteString(s.Accent.Render("━"))
			} else {
				tl.WriteString(s.Faint.Render("─"))
			}
		}
		right := ""
		if a.StepsTotal > 1 {
			right += s.Dim.Render(fmt.Sprintf("%d/%d ", a.StepsDone, a.StepsTotal))
		}
		right += tl.String() + s.Dim.Render(" "+ago(a.AgeS))
		if a.Failures > 0 {
			right += s.Error.Render(fmt.Sprintf(" ✗%d", a.Failures))
		}
		if iw < 44 {
			// narrow: the timeline goes first
			right = s.Dim.Render(ago(a.AgeS))
			if a.Failures > 0 {
				right += s.Error.Render(fmt.Sprintf(" ✗%d", a.Failures))
			}
		}
		left := cut(s.Faint.Render(br)+glyph+s.Bold.Render(clean(a.Name)), iw-wid(right)-1)
		lines = append(lines, left+strings.Repeat(" ", maxi(iw-wid(left)-wid(right), 1))+right)
		indent := "│   "
		if last {
			indent = "    "
		}
		detail := clean(a.Detail)
		var ds string
		if rest, ok := strings.CutPrefix(detail, "⧗ "); ok {
			ds = s.Accent.Render("⧗ ") + s.FG.Render(rest)
		} else if rest, ok := strings.CutPrefix(detail, "↳ "); ok {
			ds = s.Dim.Render("↳ " + rest)
		} else {
			ds = s.FG.Render(detail)
		}
		lines = append(lines, cut(s.Faint.Render(indent)+ds, iw))
	}
	for i, a := range finished {
		if i >= 3 {
			break
		}
		br, _ := branch()
		glyph := s.Sage.Render("✓ ")
		if a.State == "failed" {
			glyph = s.Error.Render("✗ ")
		}
		took := ""
		if a.TookS != nil {
			took = " · " + ago(*a.TookS)
		}
		lines = append(lines, cut(s.Faint.Render(br)+glyph+s.Dim.Render(clean(a.Name))+s.Faint.Render(took+"  "+clean(a.Detail)), iw))
	}
	if len(finished) > 3 {
		lines = append(lines, s.Faint.Render("└─")+s.Dim.Render(fmt.Sprintf("✓ %d more finished", len(finished)-3)))
	}
	extra := s.Dim.Render(fmt.Sprintf("%d running · %d done", len(running), len(finished)))
	if len(running) > 0 {
		extra = s.Accent.Render(fmt.Sprintf("%d running", len(running))) + s.Dim.Render(fmt.Sprintf(" · %d done", len(finished)))
	}
	return &section{title: "AGENTS", extra: extra, lines: lines, min: mini(len(lines), 2*mini(maxi(len(running), 1), 2)), keep: 170}
}

func extrasSection(vm *ViewModel, iw int, s Styles) *section {
	var lines []string
	for _, c := range vm.Calls {
		lines = append(lines, labelled(s.Gold.Render("◆ "), c, s.FG, iw, 2)...)
	}
	if len(vm.Facts) > 0 {
		fs := make([]string, len(vm.Facts))
		for i, f := range vm.Facts {
			fs[i] = clean(f)
		}
		lines = append(lines, labelled(s.Faint.Render("· "), strings.Join(fs, " · "), s.Dim, iw, 2)...)
	}
	for _, p := range vm.Plots {
		text := s.FG.Render(clean(p.Path))
		if p.Caption != "" {
			text = s.FG.Render(clean(p.Caption)) + s.Dim.Render("  "+clean(p.Path))
		}
		lines = append(lines, cut(s.Accent.Render("▣ ")+text, iw))
	}
	if len(lines) == 0 {
		return nil
	}
	return &section{title: "NOTES", lines: lines, min: mini(len(lines), 2), keep: 120}
}

func activitySection(vm *ViewModel, iw int, s Styles) *section {
	a := vm.Activity
	if a == nil {
		return nil
	}
	vals := make([]float64, len(a.Buckets))
	for i, b := range a.Buckets {
		vals[i] = float64(b)
	}
	head := s.Accent.Render(sparkline(vals)) + s.Dim.Render(fmt.Sprintf(" %d calls · last %s", a.Calls, ago(a.BucketS*float64(len(a.Buckets)))))
	if a.Failures > 0 {
		head += s.Error.Render(fmt.Sprintf(" · ✗ %d failed", a.Failures))
	}
	lines := []string{cut(head, iw)}
	for _, c := range a.Recent {
		g, st := "  ", s.FG
		if !c.OK {
			g, st = "✗ ", s.Error
		}
		who := ""
		if c.Who != "" {
			who = s.Dim.Render(clean(c.Who) + ": ")
		}
		lines = append(lines, cut(s.Dim.Render(fmt.Sprintf("%4s ", ago(c.AgeS)))+st.Render(g)+who+st.Render(clean(c.Summary)), iw))
	}
	return &section{title: "ACTIVITY", lines: lines, min: 1, keep: 100}
}

func historySection(vm *ViewModel, o Opts, iw int) *section {
	s := o.S
	var all []string
	for _, h := range vm.History {
		if h.Kind == "divider" {
			all = append(all, rule(clean(h.Text), iw, s))
			continue
		}
		base := s.Dim
		switch h.Kind {
		case "failure":
			base = s.Error
		case "ask":
			base = s.Gold
		case "note", "phase", "state":
			base = s.FG
		}
		st := s.Dim
		if h.Unseen {
			st = base
		}
		if h.Flash {
			st = st.Reverse(true)
		}
		mark := "  "
		if h.Unseen {
			mark = s.Unseen.Render("• ")
		}
		text := clean(h.Text)
		if h.Who != "" {
			text = clean(h.Who) + ": " + text
		}
		all = append(all, cut(mark+s.Dim.Render(fmt.Sprintf("%4s ", ago(h.AgeS)))+st.Render(text), iw))
	}
	if len(vm.PreviousHistory) > 0 {
		all = append(all, rule("earlier conversation", iw, s))
		for _, h := range vm.PreviousHistory {
			all = append(all, cut("  "+s.Faint.Render(fmt.Sprintf("%4s ", ago(h.AgeS)))+s.Dim.Render(clean(h.Text)), iw))
		}
	}
	if len(all) == 0 {
		all = append(all, s.Faint.Render("  nothing yet"))
	}
	start := mini(maxi(o.Scroll, 0), maxi(len(all)-1, 0))
	extra := s.Faint.Render("j/k")
	if start > 0 {
		extra = s.Dim.Render(fmt.Sprintf("↑ %d · g top", start))
	}
	unseen := 0
	for _, h := range vm.History {
		if h.Unseen {
			unseen++
		}
	}
	title := "HISTORY"
	if unseen > 0 {
		extra = s.Unseen.Render(fmt.Sprintf("%d new", unseen)) + s.Faint.Render(" · ") + extra
	}
	return &section{title: title, extra: extra, lines: all[start:], min: 3, keep: 90, fill: true}
}

func rule(text string, w int, s Styles) string {
	head := "╌╌ " + text + " "
	return cut(s.Faint.Render(head+strings.Repeat("╌", maxi(w-wid(head), 0))), w)
}

// ---------- fitting and framing ----------

// sectionNames is the default order of the optional sections (after NOW).
var sectionNames = []string{"progress", "watch", "plan", "investigation", "agents", "notes", "activity", "history"}

func isSectionName(n string) bool {
	for _, x := range sectionNames {
		if x == n {
			return true
		}
	}
	return false
}

// itemMark: a `[x] text` item's glyph (as the plan draws it) and its text.
func itemMark(l string, list bool, s Styles) (string, string) {
	t := strings.TrimSpace(l)
	if len(t) >= 3 && t[0] == '[' && t[2] == ']' {
		rest := strings.TrimSpace(t[3:])
		switch strings.ToLower(t[1:2]) {
		case "x":
			return s.Sage.Render("✓ "), rest
		case ">":
			return s.Accent.Render("▶ "), rest
		case "!":
			return s.Error.Render("■ "), rest
		case "?":
			return s.Gold.Render("? "), rest
		case " ":
			return s.Dim.Render("○ "), rest
		}
	}
	if list {
		return s.Dim.Render("· "), t
	}
	return "", l
}

func customSection(c *Custom, iw int, s Styles) *section {
	title := clean(c.Title)
	if strings.TrimSpace(title) == "" {
		title = clean(c.Key)
	}
	var lines []string
	for _, l := range c.Lines {
		glyph, text := itemMark(l, len(c.Lines) > 1, s)
		lines = append(lines, cut(glyph+s.FG.Render(clean(text)), iw))
	}
	if len(lines) == 0 {
		lines = append(lines, s.Faint.Render("(empty)"))
	}
	extra := ""
	if c.AgeS != nil {
		extra = s.Dim.Render(ago(*c.AgeS) + " ago")
	}
	return &section{title: strings.ToUpper(title), extra: extra, lines: lines, min: mini(len(lines), 2), keep: 100}
}

// buildSections: the ask band and NOW (with its phase and progress) first, then
// the sections the layout shows, in its order, then the rest in the default order
// minus the hidden ones; history, when not hidden, always last (it fills). Shown
// sections rank just below NOW: they are the last to shrink and to go.
func buildSections(vm *ViewModel, o Opts, iw int) []*section {
	var show, hide []string
	if vm.Layout != nil {
		show, hide = vm.Layout.Show, vm.Layout.Hide
	}
	shown, hidden := map[string]bool{}, map[string]bool{}
	for _, n := range show {
		shown[n] = true
	}
	for _, n := range hide {
		if !shown[n] { // named in both: show wins
			hidden[n] = true
		}
	}
	var secs []*section
	add := func(x *section) {
		if x != nil {
			secs = append(secs, x)
		}
	}
	add(askBand(vm, o))
	add(situation(vm, iw, o.S))
	add(phaseSection(vm, iw, o.S))
	if !hidden["progress"] {
		add(progressSection(vm, o, iw))
	}
	build := func(n string) *section {
		switch n {
		case "watch":
			return watchSection(vm, iw, o.S)
		case "plan":
			return planSection(vm, iw, o.S)
		case "investigation":
			return investigationSection(vm, iw, o.S)
		case "agents":
			return agentsSection(vm, iw, o.S)
		case "notes":
			return extrasSection(vm, iw, o.S)
		case "activity":
			return activitySection(vm, iw, o.S)
		}
		return nil // progress lives in NOW; history is added last
	}
	done := map[string]bool{}
	rank := 0
	for _, n := range show {
		if done[n] {
			continue
		}
		done[n] = true
		var x *section
		if isSectionName(n) {
			x = build(n)
		} else {
			for i := range vm.Custom {
				if vm.Custom[i].Key == n {
					x = customSection(&vm.Custom[i], iw, o.S)
					break
				}
			}
		}
		if x != nil {
			// below NOW (240), above its attached progress (220) and phase (200);
			// earlier in the list outranks later
			x.keep = 235 - mini(rank, 10)
			x.hard = 0
			rank++
			add(x)
		}
	}
	for _, n := range sectionNames {
		if !done[n] && !hidden[n] {
			add(build(n))
		}
	}
	if !hidden["history"] {
		add(historySection(vm, o, iw))
	}
	return secs
}

// chrome counts the frame lines the sections need: 2 per card (top, bottom), 1 for
// the divider above a card's attached part; compact: 1 title line per titled block.
func chrome(secs []*section, boxed bool) int {
	n := 0
	attachedDivider := false
	for _, x := range secs {
		if len(x.lines) == 0 || x.bare {
			continue
		}
		switch {
		case x.attach:
			if boxed && !attachedDivider {
				n++
				attachedDivider = true
			}
		case x.fill:
			if boxed {
				n += 2
			} else {
				n++
			}
		default:
			attachedDivider = false
			if boxed {
				n += 2
			} else if x.title != "NOW" {
				n++
			}
		}
	}
	return n
}

// fit shrinks the least important sections to their minimum, then drops them
// (activity, notes, agents, investigation, plan; never a section the layout
// shows: those rank just below NOW). If that is not enough, an
// emergency pass cuts everything to its hard minimum: the header, the ask's
// first line, the doing line and the history's title always stay.
// Returns false when it had to drop or cut hard.
func fit(secs []*section, height int, boxed bool) bool {
	total := func() int {
		t := 0
		for _, x := range secs {
			if !x.fill {
				t += len(x.lines)
			} else {
				t += mini(x.min, len(x.lines))
			}
		}
		return t + chrome(secs, boxed)
	}
	order := make([]*section, 0, len(secs))
	for _, x := range secs {
		if !x.fill {
			order = append(order, x)
		}
	}
	sort.SliceStable(order, func(i, j int) bool { return order[i].keep < order[j].keep })
	for _, x := range order {
		over := total() - height
		if over <= 0 {
			return true
		}
		x.shrink(maxi(len(x.lines)-over, x.min))
	}
	for _, x := range order {
		if total() <= height {
			return false
		}
		if x.keep < 200 {
			x.lines = nil
		}
	}
	if total() <= height {
		return false
	}
	// emergency: history down to its title, then everything to its hard minimum
	for _, x := range secs {
		if x.fill {
			x.min = 0
		}
	}
	for _, x := range order {
		over := total() - height
		if over <= 0 {
			break
		}
		if x.hard == 0 && x.keep < 240 {
			x.lines = nil
			continue
		}
		x.shrink(maxi(len(x.lines)-over, maxi(x.hard, 1)))
	}
	return false
}

func frameTop(title, extra string, w int, s Styles, border lipgloss.Style, boxed bool) string {
	tl := s.Title.Render(title)
	if boxed {
		left := border.Render("╭─ ") + tl + " "
		right := ""
		if extra != "" {
			right = " " + extra + border.Render(" ─╮")
		} else {
			right = border.Render("╮")
		}
		if wid(left)+wid(right)+1 > w {
			right = border.Render("╮")
		}
		left = cut(left, w-wid(right)-1)
		return left + border.Render(strings.Repeat("─", maxi(w-wid(left)-wid(right), 0))) + right
	}
	left := border.Render("─ ") + tl + " "
	right := ""
	if extra != "" {
		right = " " + extra + border.Render(" ─")
	}
	if wid(left)+wid(right)+1 > w {
		right = ""
	}
	left = cut(left, w-wid(right))
	return left + border.Render(strings.Repeat("─", maxi(w-wid(left)-wid(right), 0))) + right
}

func renderLine(l string, iw int, s Styles) string {
	if n, ok := strings.CutPrefix(l, "\x00more "); ok {
		return s.Faint.Render(pad("… "+n+" more", iw))
	}
	return pad(l, iw)
}

// Render lays the view model out in exactly o.Height lines of o.Width cells.
func Render(vm *ViewModel, o Opts) string {
	w, h := o.Width, o.Height
	if w <= 0 || h <= 0 {
		return ""
	}
	s := o.S
	out := []string{headerLine(vm, o)}
	boxed := w >= 30 && h >= 14
	var secs []*section
	if boxed {
		secs = buildSections(vm, o, w-4)
		if !fit(secs, h-1, true) {
			boxed = false
		}
	}
	if !boxed {
		secs = buildSections(vm, o, w-2)
		fit(secs, h-1, false)
	}
	iw := w - 2
	if boxed {
		iw = w - 4
	}
	body := func(l string, border lipgloss.Style) string {
		if boxed {
			return border.Render("│") + " " + renderLine(l, iw, s) + " " + border.Render("│")
		}
		return " " + renderLine(l, iw, s) + " "
	}
	var open *section // the card currently open
	var openBorder lipgloss.Style
	divided := false
	closeCard := func() {
		if open != nil && boxed {
			out = append(out, openBorder.Render("╰"+strings.Repeat("─", w-2)+"╯"))
		}
		open = nil
	}
	for _, x := range secs {
		if len(x.lines) == 0 {
			continue
		}
		border := s.Faint
		if x.warn {
			border = s.Gold
		}
		switch {
		case x.bare:
			closeCard()
			out = append(out, x.lines...)
		case x.attach:
			if open != nil && boxed && !divided {
				out = append(out, openBorder.Render("├"+strings.Repeat("╌", w-2)+"┤"))
				divided = true
			}
			for _, l := range x.lines {
				out = append(out, body(l, openBorder))
			}
		case x.fill:
			closeCard()
			room := h - len(out)
			if room <= 0 {
				break
			}
			out = append(out, frameTop(x.title, x.extra, w, s, border, boxed))
			rows := room - 1
			if boxed {
				rows = room - 2
			}
			for i := 0; i < rows; i++ {
				l := ""
				if i < len(x.lines) {
					l = x.lines[i]
				}
				out = append(out, body(l, border))
			}
			if boxed && room >= 2 {
				out = append(out, border.Render("╰"+strings.Repeat("─", w-2)+"╯"))
			}
		default:
			closeCard()
			if boxed || x.title != "NOW" {
				out = append(out, frameTop(x.title, x.extra, w, s, border, boxed))
			}
			for _, l := range x.lines {
				out = append(out, body(l, border))
			}
			open, openBorder, divided = x, border, false
		}
	}
	closeCard()
	if len(out) > h {
		out = out[:h]
	}
	for len(out) < h {
		out = append(out, "")
	}
	for i, l := range out {
		out[i] = pad(l, w)
	}
	return strings.Join(out, "\n")
}
