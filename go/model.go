package main

// The view model printed by `agent-status snapshot SESSION`: a mirror of the Rust
// structs in src/viewmodel.rs (serde's default field names; Options are null).
// Every judgement is made there; this program only lays it out.

type ViewModel struct {
	V               int            `json:"v"`
	Now             float64        `json:"now"`
	Session         string         `json:"session"`
	Title           string         `json:"title"`
	Header          Header         `json:"header"`
	Ask             *Ask           `json:"ask"`
	Goal            *string        `json:"goal"`
	Doing           *Doing         `json:"doing"`
	Running         *Cmd           `json:"running"`
	Latest          *Cmd           `json:"latest"`
	Why             *string        `json:"why"`
	Next            *string        `json:"next"`
	Confidence      *string        `json:"confidence"`
	Hint            *string        `json:"hint"`
	Phase           *Phase         `json:"phase"`
	Progress        *Progress      `json:"progress"`
	Watch           *Watch         `json:"watch"`
	Plan            *Plan          `json:"plan"`
	Investigation   *Investigation `json:"investigation"`
	Agents          []AgentRow     `json:"agents"`
	Calls           []string       `json:"calls"`
	Facts           []string       `json:"facts"`
	Plots           []Plot         `json:"plots"`
	Activity        *Activity      `json:"activity"`
	History         []Hist         `json:"history"`
	PreviousHistory []Hist         `json:"previous_history"`
}

type Header struct {
	// working | waiting | waiting_on_you | your_turn | blocked | done | failed
	State        string   `json:"state"`
	Alive        bool     `json:"alive"`
	ElapsedS     *float64 `json:"elapsed_s"`
	LastPostAgeS *float64 `json:"last_post_age_s"`
	QuietS       *float64 `json:"quiet_s"`
}

type Ask struct {
	Question string  `json:"question"`
	Guess    *string `json:"guess"`
	Default  *string `json:"default"`
}

type Doing struct {
	Text   string `json:"text"`
	Posted bool   `json:"posted"`
}

type Cmd struct {
	Who     string  `json:"who"`
	Summary string  `json:"summary"`
	OK      bool    `json:"ok"`
	AgeS    float64 `json:"age_s"`
}

type Phase struct {
	Steps   []string `json:"steps"`
	Current *int     `json:"current"`
	AllDone bool     `json:"all_done"`
}

type Progress struct {
	Done   float64   `json:"done"`
	Total  *float64  `json:"total"`
	Unit   string    `json:"unit"`
	Frac   *float64  `json:"frac"`
	Eta    *string   `json:"eta"`
	Rate   *string   `json:"rate"`
	StaleS *float64  `json:"stale_s"`
	Spark  []float64 `json:"spark"`
	Live   bool      `json:"live"`
}

type Watch struct {
	Path    string   `json:"path"`
	Lines   []string `json:"lines"`
	AgeS    *float64 `json:"age_s"`
	Stalled bool     `json:"stalled"`
}

type Item struct {
	// plan: done | doing | todo | blocked | waiting | failed; evidence: for | against | neutral
	Mark string `json:"mark"`
	Text string `json:"text"`
}

type Plan struct {
	Items     []Item `json:"items"`
	Done      int    `json:"done"`
	Total     int    `json:"total"`
	FromTodos bool   `json:"from_todos"`
}

type Investigation struct {
	Question   *string `json:"question"`
	Hypothesis *string `json:"hypothesis"`
	Confidence *string `json:"confidence"`
	Finding    bool    `json:"finding"`
	Evidence   []Item  `json:"evidence"`
}

type AgentRow struct {
	Name       string   `json:"name"`
	Short      string   `json:"short"`
	Running    bool     `json:"running"`
	State      string   `json:"state"`
	Detail     string   `json:"detail"`
	AgeS       float64  `json:"age_s"`
	TookS      *float64 `json:"took_s"`
	StepsDone  int      `json:"steps_done"`
	StepsTotal int      `json:"steps_total"`
	Failures   uint64   `json:"failures"`
	Timeline   []bool   `json:"timeline"`
}

type Plot struct {
	Path    string `json:"path"`
	Caption string `json:"caption"`
}

type Activity struct {
	Buckets  []uint32 `json:"buckets"`
	BucketS  float64  `json:"bucket_s"`
	Calls    uint64   `json:"calls"`
	Failures uint64   `json:"failures"`
	Recent   []Cmd    `json:"recent"`
}

type Hist struct {
	AgeS float64 `json:"age_s"`
	Who  string  `json:"who"`
	// note | state | ask | plan_done | phase | agent | failure | divider
	Kind   string `json:"kind"`
	Text   string `json:"text"`
	Unseen bool   `json:"unseen"`
	Flash  bool   `json:"flash"`
}
