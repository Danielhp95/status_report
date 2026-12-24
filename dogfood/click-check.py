#!/usr/bin/env python3
"""A click on an artifact row reaches the right target, end to end, with no real app.

Runs this checkout's build (target/debug) in a tmux server of its own (`-L`, its own
socket, killed at the end), attached from a pty that plays kitty: a stand-in for
Claude's pane on the left (focused), the pane on the right showing a scratch session
with a doc, a set of three pictures, a page and a commit. `xdg-open` is a fake that logs
its arguments. Then, typed into the client as kitty would send them:

1. a right-click on picture b's label: a popup runs `agent-status preview` on b.png
   (its kitty transmit reaches the client), nothing opens, `q` closes it;
2. a click on picture a: xdg-open gets a.png, focus goes back to the left pane
   (`last-pane`), and the set stays drawn though the click marked it seen; a click
   on the set's own row closes it;
3. a click on the doc's row: the editor (a fake `nvim`) gets the doc's path in a
   popup, focus goes back; a right-click pages it in a popup;
4. a click on the page's row: xdg-open gets its URL;
5. a click on the commit's row: nothing opens, the footer says why;
6. `prefix a` from the left pane: tmux's menu lists what opens under the pane's
   numbers, and the doc's number opens the doc, the page's the page;
7. "since you looked", all of it seen by now, is one line; the wheel over it opens the
   older entries without taking focus, and folds them; a click into the pane moves nothing,
   `j` opens them there, and leaving the pane folds them. What came while away is counted
   and shown, stays new while the pane has the focus, and is seen once it is left;
8. `?` in the focused pane opens the window with every key and closes it; `→` opens an
   agent's page and `esc` leaves it; `r` leaves the session and its running helper one
   request each, a second `r` no more of them, and the count goes up as they post;
9. on the helper's page a click on its last line opens the box: what is typed and pasted
   there, `q` and `?` too, goes on ⏎ to that helper alone, whose next hook hands it over;
10. `a` opens the window with the answers to the question that is up: a number, a click or
   words of one's own send one, with the question, to who asked; one that came too late
   stays; on a prompt of Claude Code's `a` only gives focus to the session's pane.

usage: nix develop -c cargo build && python3 -I dogfood/click-check.py
Touches nothing outside a temporary folder and its own tmux server.
"""

import base64, fcntl, os, pty, re, shutil, struct, subprocess, sys, tempfile, termios, threading, time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.path.join(ROOT, "target", "debug")
SOCK = f"as-click-check-{os.getpid()}"
W, H = 200, 50
ok = True


def check(name, cond, detail=""):
    global ok
    ok &= bool(cond)
    print(f"{'PASS' if cond else 'FAIL'}  {name}" + (f"\n      {detail}" if detail and not cond else ""))


def png(path, w, h):
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" + struct.pack(">II", w, h) + bytes([8, 6, 0, 0, 0]))


tmp = tempfile.mkdtemp(prefix="as-click-")
try:
    store, work, fakebin, rt = (os.path.join(tmp, d) for d in ("store", "work", "bin", "run"))
    for d in (store, work, fakebin, rt):
        os.makedirs(d)
    os.chmod(rt, 0o700)
    open(os.path.join(rt, "wayland-check"), "w").close()  # a display socket, as far as the pane can tell
    opened = os.path.join(tmp, "opened.log")
    with open(os.path.join(fakebin, "xdg-open"), "w") as f:
        f.write(f"#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{opened}'\n")
    os.chmod(os.path.join(fakebin, "xdg-open"), 0o755)
    edited = os.path.join(tmp, "edited.log")
    with open(os.path.join(fakebin, "nvim"), "w") as f:
        f.write(f"#!/bin/sh\nfor a; do :; done\nprintf '%s\\n' \"$a\" >> '{edited}'\n")
    os.chmod(os.path.join(fakebin, "nvim"), 0o755)
    doc = os.path.join(work, "RANKED.md")
    with open(doc, "w") as f:
        f.write("# Only-in-the-file marker\n")
    pics = {k: os.path.join(work, f"header-{k}.png") for k in "abc"}
    for p in pics.values():
        png(p, 390, 200)

    env = {k: v for k, v in os.environ.items() if not k.startswith(("TMUX", "SSH_", "KITTY", "AGENT_STATUS", "CLAUDE"))}
    env.update(
        TERM="xterm-kitty",
        PATH=f"{fakebin}:{BIN}:{env.get('PATH', '')}",
        AGENT_STATUS_DIR=store,
        XDG_RUNTIME_DIR=rt,
        WAYLAND_DISPLAY="wayland-check",
        TMUX_TMPDIR=tmp,  # the server's socket in the temporary folder, gone with it
        DISPLAY="",
        EDITOR="nvim",
        VISUAL="",
        AGENT_STATUS_SESSION="check",
        AGENT_STATUS_AGENT="main",
    )
    post = (
        "goal: check clicks\ndoing: checking\n"
        f"artifact: {doc} — ranked size cuts\n"
        f"artifact pick: a={pics['a']} b={pics['b']} c={pics['c']} \"which header?\"\n"
    )
    notes = ["first of three", "second of three", "third of three"]
    for text in [post, *(f"note: {n}" for n in notes)]:
        subprocess.run([os.path.join(BIN, "agent-status")], input=text, text=True, env=env, check=True, capture_output=True)
    events = os.path.join(store, "check", "events.jsonl")
    now = time.time()
    with open(events, "a") as f:
        import json

        for i, (kind, name, target) in enumerate([("page", "Search ranking options", "https://claude.ai/artifact/0f1e2d3c"), ("commit", "feat(search): fuzzy", "eb291a7")]):
            f.write(json.dumps({"v": 2, "ts": now - 20 + i, "session": "check", "agent": "main", "kind": "artifact", "data": {"kind": kind, "name": name, "target": target}}) + "\n")

    conf = os.path.join(tmp, "tmux.conf")
    with open(conf, "w") as f:
        f.write("set -g mouse on\nset -g focus-events on\nset -g allow-passthrough on\nset -as terminal-features '*:hyperlinks'\nset -g default-terminal tmux-256color\nset -g status off\n")
        f.write(f"bind a run-shell -b \"{os.path.join(BIN, 'agent-status')} menu '#{{pane_id}}' '#{{client_name}}'\"\n")

    def t(*a):
        return subprocess.run(["tmux", "-L", SOCK, *a], capture_output=True, text=True, env=env)

    pid, fd = pty.fork()
    if pid == 0:
        os.execvpe("tmux", ["tmux", "-L", SOCK, "-f", conf, "new-session", "-x", str(W), "-y", str(H), "sleep 600"], env)
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", H, W, 0, 0))
    out = bytearray()

    def reader():
        while True:
            try:
                b = os.read(fd, 65536)
            except OSError:
                break
            if not b:
                break
            out.extend(b)

    threading.Thread(target=reader, daemon=True).start()
    time.sleep(1.0)
    t("split-window", "-h", "-l", "110", f"{os.path.join(BIN, 'agent-status-view')} check")
    time.sleep(1.5)
    panes = t("list-panes", "-F", "#{pane_id} #{pane_left} #{pane_top} #{pane_active}").stdout.split("\n")
    panes = [p.split() for p in panes if p.strip()]
    left = next(p for p in panes if p[1] == "0")
    view = next(p for p in panes if p[1] != "0")
    vx, vy = int(view[1]), int(view[2])
    t("select-pane", "-t", left[0])
    time.sleep(0.5)

    def screen():
        return t("capture-pane", "-p", "-t", view[0]).stdout.split("\n")

    def row_of(word):
        for i, l in enumerate(screen()):
            if word in l:
                return i, l
        return None, None

    def active():
        return t("display", "-p", "#{pane_id}").stdout.strip()

    def press(btn, x, y):
        # SGR coordinates are 1-based, the client's whole screen
        os.write(fd, f"\x1b[<{btn};{vx + x + 1};{vy + y + 1}M".encode())
        time.sleep(0.05)
        os.write(fd, f"\x1b[<{btn};{vx + x + 1};{vy + y + 1}m".encode())
        time.sleep(0.8)

    def log():
        return open(opened).read() if os.path.exists(opened) else ""

    def edits():
        return open(edited).read() if os.path.exists(edited) else ""

    def until(cond, secs=5.0):
        end = time.time() + secs
        while time.time() < end and not cond():
            time.sleep(0.05)
        return cond()

    def labels():
        return next(((i, l) for i, l in enumerate(screen()) if re.search(r"\ba\s{3,}b\s{3,}c\b", l)), (None, None))

    uri = ("file://" + open("/proc/sys/kernel/hostname").read().strip()).encode()
    if os.environ.get("CLICK_CHECK_DEBUG"):
        i = out.find(b"]8;")
        print(repr(bytes(out[i - 40 : i + 200])) if i >= 0 else "no OSC 8 at all")
    check("0. the rows carry OSC 8 links to the client (shift+click in kitty)", b"\x1b]8;" in out and uri in out, "")

    # the set first, while it is new (drawn open)
    lab = labels()
    check("the set's pictures are drawn with their labels", lab[0] is not None, "\n".join(screen()))
    if lab[0] is not None:
        bx = re.search(r"\ba\s{3,}(b)\s{3,}c\b", lab[1]).start(1)
        mark = len(out)
        press(2, bx, lab[0])
        time.sleep(1.0)
        sent = bytes(out[mark:])
        want = base64.b64encode(os.path.realpath(pics["b"]).encode())
        check("1. a right-click on picture b previews b.png in a popup (kitty transmit)", want in sent and b"header-b.png" in sent, repr(sent[-400:]))
        check("1. nothing opens on a right-click", log() == "", log())
        os.write(fd, b"q")
        time.sleep(0.8)
        check("1. q closes the popup, focus is back on the left", active() == left[0], f"active {active()}")
        lab = labels()
        ax = re.search(r"\b(a)\s{3,}b\s{3,}c\b", lab[1]).start(1)
        press(0, ax, lab[0] + 2)  # a row of picture a's placeholder
        check("2. a click on picture a opens a.png", log().strip().endswith(os.path.realpath(pics["a"])), log())
        check("2. focus goes back to the pane the click came from", active() == left[0], f"active {active()}, left {left[0]}")
        time.sleep(1.0)
        check("2. the set stays drawn once seen, to pick among", labels()[0] is not None, "\n".join(screen()))
        r, _ = row_of("which header?")
        press(0, 12, r)
        time.sleep(0.5)
        check("2. a click on the set's row closes it", labels()[0] is None and log().count("\n") == 1, "\n".join(screen()))

    r, line = row_of("RANKED.md")
    check("the pane draws the doc's row", r is not None, "\n".join(screen()))
    press(0, 12, r)
    check("3. a click on the doc's row opens it in the editor, in a popup", until(lambda: edits().strip() == os.path.realpath(doc)), edits())
    check("3. focus goes back", active() == left[0], f"active {active()}, left {left[0]}")

    mark = len(out)
    press(2, 12, r)
    time.sleep(1.5)
    sent = bytes(out[mark:])
    check("3. a right-click on the doc pages it read-only in a popup", b"Only-in-the-file" in sent and log().count("\n") == 1 and edits().count("\n") == 1, repr(sent[-300:]))
    os.write(fd, b"q")
    time.sleep(0.8)

    r, line = row_of("Search ranking options")
    press(0, 12, r)
    check("4. the page's row carries its link too", b"\x1b]8;id=" in out and b";https://claude.ai/artifact/0f1e2d3c\x1b\\" in out, "")
    check("4. a click on the page's row opens its URL", log().strip().endswith("https://claude.ai/artifact/0f1e2d3c"), log())

    before = log()
    r, line = row_of("eb291a7")
    press(0, 12, r)
    time.sleep(0.3)
    check("5. a click on the commit opens nothing", log() == before, log())
    check("5. the footer says why", any("commits open nothing yet" in l for l in screen()), "\n".join(screen()))

    def menu(number, want):
        mark = len(out)
        t("select-pane", "-t", left[0])
        os.write(fd, b"\x02a")
        # the whole menu: its last row's key, which the pane's own redraws never hold
        until(lambda: b"(4)" in bytes(out[mark:]))
        text = bytes(out[mark:])
        shown = want in text
        if os.environ.get("CLICK_CHECK_DEBUG"):
            print(repr(text))
        os.write(fd, number.encode())
        return shown, text

    def number_of(word):
        return screen()[row_of(word)[0]][:2].strip(" ▸")

    n_doc, n_page = number_of("RANKED.md"), number_of("Search ranking options")
    shown, text = menu(n_doc, b"which header?")
    check("6. prefix a lists what opens, not the commit", shown and b"(1)" in text and b"(2)" in text and b"(3)" not in text, repr(text[-600:]))
    check("6. the doc's number opens the doc", until(lambda: edits().count("\n") == 2), f"{n_doc=} {edits()}")
    time.sleep(0.5)
    n = log().count("\n")
    menu(n_page, b"which header?")
    check("6. the page's number opens the page", until(lambda: log().count("\n") == n + 1) and log().strip().endswith("0f1e2d3c"), f"{n_page=} {log()}")
    check("6. focus stays where it was", active() == left[0], f"active {active()}")

    def since():
        rows = screen()
        at = next((i for i, l in enumerate(rows) if "SINCE YOU LOOKED" in l), len(rows))
        # what fills free rows comes after it
        end = next((i for i, l in enumerate(rows) if i > at and l.startswith("▌")), len(rows))
        return at, [l for l in rows[at:end] if l.strip()]

    def folded(earlier=3):
        rows = since()[1]
        return len(rows) == 1 and f"nothing new · {earlier} earlier" in rows[0]

    def opened_up():
        return all(any(n in l for l in since()[1]) for n in notes)

    def wheel(btn):
        os.write(fd, f"\x1b[<{btn};{vx + 13};{vy + since()[0] + 1}M".encode())

    check("7. all seen: since you looked is one line", until(folded), "\n".join(screen()))
    wheel(65)
    check("7. the wheel opens every older entry", until(opened_up), "\n".join(screen()))
    check("7. without taking focus", active() == left[0], f"active {active()}")
    wheel(64)
    check("7. the wheel back folds it", until(folded), "\n".join(screen()))
    press(0, 12, since()[0])
    check("7. a click into the pane moves nothing", until(lambda: active() == view[0]) and folded(), "\n".join(screen()))
    os.write(fd, b"j")
    check("7. j opens it there", until(opened_up), "\n".join(screen()))
    t("select-pane", "-t", left[0])
    check("7. leaving the pane folds it", until(folded), "\n".join(screen()))
    subprocess.run([os.path.join(BIN, "agent-status")], input="note: while away", text=True, env=env, check=True, capture_output=True)

    def one_new():
        rows = since()[1]
        return len(rows) == 2 and "1 new · 3 earlier" in rows[0] and "while away" in rows[1]

    check("7. what came while away is counted and shown", until(one_new), "\n".join(screen()))
    press(0, 12, since()[0])
    until(lambda: active() == view[0])
    time.sleep(1.5)
    check("7. it stays new while the pane has the focus", active() == view[0] and one_new(), "\n".join(screen()))
    t("select-pane", "-t", left[0])
    check("7. and is seen once the pane is left", until(lambda: folded(4)), "\n".join(screen()))

    def shown(*words):
        return lambda: all(any(w in l for l in screen()) for w in words)

    def said_by(agent, text):
        subprocess.run([os.path.join(BIN, "agent-status")], input=text, text=True, env={**env, "AGENT_STATUS_AGENT": agent}, check=True, capture_output=True)

    def requests():
        box = os.path.join(store, "check", "inbox")
        return sorted(a for a in os.listdir(box) if os.path.exists(os.path.join(box, a, "refresh"))) if os.path.isdir(box) else []

    def step(**who):
        event = {"session_id": "check", "cwd": work, "hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_use_id": "t9", "tool_input": {"command": "true"}, "tool_response": {}, **who}
        return subprocess.run([os.path.join(BIN, "agent-status"), "hook", "PostToolUse"], input=json.dumps(event), text=True, env=env, capture_output=True).stdout

    # the session's own hooks say that it can be reached
    step()
    # a helper that has been at work for a while, and a main session that posted long ago
    with open(events, "r+") as f:
        old = [json.loads(l) for l in f]
        for e in old:
            e["ts"] -= 600
        started = {"v": 2, "ts": now - 500, "session": "check", "agent": "h1", "kind": "agent_start", "data": {"type": "general-purpose", "task": "Fetch the lessons"}}
        f.seek(0)
        f.truncate()
        f.write("".join(json.dumps(e) + "\n" for e in [*old, started]))
    t("respawn-pane", "-k", "-t", view[0])
    until(shown("Fetch the lessons"))
    press(0, 12, since()[0])
    until(lambda: active() == view[0])
    check("8. the focused pane says where its keys are, in one place", until(shown("? keys")) and "".join(screen()).count("? keys") == 1, "\n".join(screen()))
    os.write(fd, b"?")
    check("8. ? lists the keys over the pane", until(shown("MOVING AROUND", "THE PANE", "ask the agents for a fresh status")), "\n".join(screen()))
    os.write(fd, b"?")
    check("8. ? again closes it", until(lambda: not shown("MOVING AROUND")()), "\n".join(screen()))
    os.write(fd, b"\x1b[C\x1b[C")
    check("8. the arrows open an agent's page", until(shown("2 of 2", "esc back")), "\n".join(screen()))
    os.write(fd, b"\x1b")
    check("8. esc goes back", until(lambda: not shown("esc back")()), "\n".join(screen()))
    os.write(fd, b"r")
    check("8. r asks the session and its helper", until(shown("asked 2 agents, 0 answered")) and requests() == ["h1", "main"], f"{requests()} " + "\n".join(screen()))
    os.write(fd, b"r")
    time.sleep(0.8)
    check("8. r again adds no request", requests() == ["h1", "main"] and shown("asked 2 agents, 0 answered")(), f"{requests()} " + "\n".join(screen()))
    said_by("h1", "doing: fetching lesson 4")
    check("8. one post counts as one answer", until(shown("asked 2 agents, 1 answered", "not yet: main")), "\n".join(screen()))
    said_by("main", "doing: still checking")
    check("8. and the last one as all", until(shown("asked 2 agents, all answered")), "\n".join(screen()))

    def mail(agent):
        box = os.path.join(store, "check", "inbox", agent)
        return [json.load(open(os.path.join(box, f)))["text"] for f in sorted(os.listdir(box)) if f[0].isdigit()] if os.path.isdir(box) else []

    os.write(fd, b"\x1b[C\x1b[C")
    until(shown("2 of 2", "write to"))
    press(0, 12, next(i for i, l in enumerate(screen()) if "write to" in l))
    check("9. a click on the line opens the box", until(shown("⏎ send", "at its next step")), "\n".join(screen()))
    os.write(fd, b"any corks? q")
    os.write(fd, b"\x1b[200~\none two\x1b[201~")
    check("9. every key is text there", until(shown("any corks? q", "one two")), "\n".join(screen()))
    os.write(fd, b"\r")
    check("9. ⏎ sends it to that agent alone", until(lambda: mail("h1") == ["any corks? q\none two"]) and not mail("main"), f"{mail('h1')} {mail('main')}")
    check("9. the page says it waits", until(shown("✉ any corks? q")) and until(shown("waiting for its next step")), "\n".join(screen()))
    check("9. the main agent's step doesn't get it", "corks" not in step())
    check("9. the helper's next step does", "any corks? q" in step(agent_id="h1", agent_type="general-purpose") and not mail("h1"))
    said_by("h1", "note: two corks")
    check("9. the page says it was picked up", until(shown("picked up")), "\n".join(screen()))

    def answers(agent):
        box = os.path.join(store, "check", "inbox", agent)
        got = [json.load(open(os.path.join(box, f))) for f in sorted(os.listdir(box)) if f[0].isdigit()] if os.path.isdir(box) else []
        return [(m["text"], m.get("answers", {}).get("question")) for m in got]

    os.write(fd, b"\x1b")
    until(lambda: not shown("esc back")())
    said_by("h1", "ask: Which lesson first? | options: The short one; The long one, twice | guess: The short one")
    check("10. the band says how to answer", until(shown("Which lesson first?")) and shown("a to answer")(), "\n".join(screen()))
    os.write(fd, b"a")
    check("10. a shows the answers", until(shown("2  The long one, twice")) and shown("› 1  The short one  my guess", "3  Something else")(), "\n".join(screen()))
    os.write(fd, b"2")
    check("10. a number sends that one, with the question, to who asked", until(lambda: answers("h1") == [("The long one, twice", "Which lesson first?")]) and not mail("main"), f"{answers('h1')} {mail('main')}")
    check("10. the band says where it is", until(shown("✉ The long one, twice · waiting for its next step")), "\n".join(screen()))
    check("10. the helper's next step gets both", (lambda got: "The long one, twice" in got and "Which lesson first?" in got)(step(agent_id="h1", agent_type="general-purpose")))
    said_by("h1", "ask: -")
    check("10. and the band goes once it is taken down", until(lambda: not shown("Which lesson first?")()), "\n".join(screen()))
    said_by("main", "ask: Shall I go on?")
    until(shown("Shall I go on?"))
    y = next(i for i, l in enumerate(screen()) if "Shall I go on?" in l)
    press(0, 12, y)
    check("10. a click on the band opens it too", until(shown("1  Yes")) and shown("2  No")(), "\n".join(screen()))
    time.sleep(0.6)
    press(0, 80, next(i for i, l in enumerate(screen()) if "3  Something else" in l))
    until(shown("⏎ send · esc back"))
    os.write(fd, b"a bit later, q")
    until(shown("a bit later, q"))
    said_by("main", "ask: Shall I delete it?")
    check("10. a question that changed meanwhile is said", until(shown("it asks something else by now")), "\n".join(screen()))
    os.write(fd, b"\r")
    time.sleep(0.8)
    check("10. and gets no answer", not mail("main") and shown("a bit later, q")(), f"{mail('main')} " + "\n".join(screen()))
    os.write(fd, b"\x1b")
    until(shown("3  Something else  not sent"))
    time.sleep(0.8)  # tmux takes two of them at once for one key
    os.write(fd, b"\x1b")
    until(lambda: not shown("Something else")() and not shown("esc back")())
    said_by("main", "ask: -")
    meta = os.path.join(store, "check", "meta.json")
    with open(meta) as f:
        m = json.load(f)
    with open(meta, "w") as f:
        json.dump({**m, "tmux_pane": left[0]}, f)
    with open(events, "a") as f:
        f.write(json.dumps({"v": 2, "ts": time.time(), "session": "check", "agent": "main", "kind": "waiting", "data": {"tool": "Bash", "summary": "Bash", "what": "Push it", "question": ""}}) + "\n")
    check("10. a real prompt says where it is answered", until(shown("a takes you there to answer")), "\n".join(screen()))
    typed = subprocess.run(["tmux", "-L", SOCK, "capture-pane", "-p", "-t", left[0]], text=True, capture_output=True, env={**os.environ, "TMUX_TMPDIR": tmp}).stdout
    os.write(fd, b"a")
    check("10. a goes there", until(lambda: active() == left[0]), "\n".join(screen()))
    after = subprocess.run(["tmux", "-L", SOCK, "capture-pane", "-p", "-t", left[0]], text=True, capture_output=True, env={**os.environ, "TMUX_TMPDIR": tmp}).stdout
    check("10. and types nothing", typed == after, after)
finally:
    subprocess.run(["tmux", "-L", SOCK, "kill-server"], capture_output=True, env={**os.environ, "TMUX_TMPDIR": tmp})
    try:
        os.waitpid(pid, 0)
    except (NameError, ChildProcessError):
        pass
    shutil.rmtree(tmp, ignore_errors=True)

print("ok" if ok else "FAILED")
sys.exit(0 if ok else 1)
