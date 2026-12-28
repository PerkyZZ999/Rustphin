#!/usr/bin/python3 -I
"""Drives a sandboxed Rustphin through RUNE's inspector (docs/testing.md, "Exploratory testing").

    rust-tc explore [SECONDS] [SEED...]     random users, one process for each seed

The sandbox shows Rustphin no home folder, drive, bus or network of this machine.
"""
import collections, json, os, random, re, shutil, socket, stat, subprocess, sys, time

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
OUT = ROOT + "/target/explore"
BINARY = OUT + "/build/debug/rustphin"
DRIVES = OUT + "/build/debug/examples/fake_udisks2"
ADMIN = OUT + "/build/debug/examples/fake_admin_helper"
HOME = "/home/tester"
BUS = """<busconfig><type>%s</type><listen>unix:path=/tmp/%s</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>"""
START = """dbus-daemon --config-file=/opt/system.conf --fork; dbus-daemon --config-file=/opt/session.conf --fork
export DBUS_SYSTEM_BUS_ADDRESS=unix:path=/tmp/system DBUS_SESSION_BUS_ADDRESS=unix:path=/tmp/session
/opt/drives /home/tester/.drives > /sock/drives.log 2>&1 & sleep 0.3
RUST_BACKTRACE=1 /opt/admin /home/tester/Files > /sock/admin.log 2>&1 &
exec /opt/rustphin "$@" """
# Buttons that may lose data by design. The random user never presses them, so any lost content is a bug.
DESTRUCTIVE = re.compile(r"replace|for good|empty the trash|delete permanently|overwrite|merge|remember|apply to all", re.I)
AVOID = re.compile(r"chrome/(close|minimise|maximise)|settings/row/ask|settings/.*reset")
KEYS = """ctrl+a ctrl+c ctrl+x ctrl+v ctrl+z ctrl+shift+Z ctrl+d Delete F2 F3 F4 F5 F6 F10 Escape Escape Escape Enter Tab
shift+Tab ArrowUp ArrowDown ArrowLeft ArrowRight Home End PageUp PageDown shift+ArrowDown shift+End ctrl+t ctrl+shift+T
ctrl+Tab ctrl+f ctrl+s ctrl+l ctrl+i ctrl+h ctrl+k ctrl+n alt+ArrowLeft alt+ArrowRight alt+ArrowUp alt+Enter alt+Home
ctrl+1 ctrl+2 ctrl+3 ctrl+4 ctrl++ ctrl+- ctrl+0 shift+F10 F7 F9 F11 F12 ctrl+shift+N ctrl+alt+N ctrl+b""".split()
WORDS = ["a", "new name", "../..", "*.txt", "é日本", "x/y", "  ", ".", "file1.txt", "/", "~", "[", "\\", "%s", "a" * 260, "-rf", "🦀"]


class Lost(Exception):
    """The application closed its window or ended."""


class App:
    """One Rustphin in a sandbox. `path(p)` is the host's path of `~/p` in it."""

    def __init__(self, folder, size=(1000, 700), args=("Files",), text_scale=1.0, env=(), fresh=True, small=False):
        self.dir, self.size, self.args, self.scale, self.env = os.path.abspath(folder), size, args, text_scale, env
        if fresh:
            unlock(self.dir)
            shutil.rmtree(self.dir, ignore_errors=True)
        for sub in ("home/Files", "other", "sock", "run"):
            os.makedirs(f"{self.dir}/{sub}", mode=0o700, exist_ok=True)
        os.makedirs(OUT + "/shaders", exist_ok=True)
        self.small = small
        self.process, self.calls, self.actions = None, 0, []

    def path(self, inside="Files"):
        return f"{self.dir}/home/{inside}"

    def start(self):
        for bus in ("system", "session"):
            open(f"{self.dir}/{bus}.conf", "w").write(BUS % (bus, bus))
        if os.path.lexists(self.dir + "/sock/rune"):
            os.unlink(self.dir + "/sock/rune")
        for drive in ["Other drive"] + ["Small drive"] * self.small:
            os.makedirs(self.path(drive), exist_ok=True)
        ro = lambda a, b: ["--ro-bind", a, b]
        command = ["bwrap", "--unshare-all", "--die-with-parent", "--new-session", *ro("/usr", "/usr"), *ro("/etc", "/etc"), *ro("/sys", "/sys"), *ro("/var/cache/fontconfig", "/var/cache/fontconfig"),
                   "--symlink", "usr/bin", "/bin", "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib", "/lib64",
                   "--proc", "/proc", "--dev", "/dev", "--dev-bind", "/dev/dri", "/dev/dri", "--tmpfs", "/tmp", "--tmpfs", "/run", "--tmpfs", "/home",
                   "--bind", self.dir + "/home", HOME, "--bind", self.dir + "/other", HOME + "/Other drive",
                   "--bind", self.dir + "/run", "/run/user/1000", "--bind", self.dir + "/sock", "/sock", "--bind", OUT + "/shaders", "/shaders",
                   *ro(BINARY, "/opt/rustphin"), *ro(DRIVES, "/opt/drives"), *ro(ADMIN, "/opt/admin"),
                   *ro(self.dir + "/system.conf", "/opt/system.conf"),
                   *ro(self.dir + "/session.conf", "/opt/session.conf"), "--chdir", "/sock", "--clearenv"]
        if self.small:  # A drive of 4 MB, to fill. This side cannot see its files, so random users do not get it.
            command[-3:-3] = ["--size", "4000000", "--tmpfs", HOME + "/Small drive"]
        for name, value in {"PATH": "/usr/bin", "HOME": HOME, "XDG_RUNTIME_DIR": "/run/user/1000", "LANG": "C.UTF-8", "RUST_BACKTRACE": "1",
                            "RUSTPHIN_LOG": "info", "RUSTPHIN_ADMIN_BUS": "session", "NO_COLOR": "1", "MESA_SHADER_CACHE_DIR": "/shaders", **dict(self.env)}.items():
            command += ["--setenv", name, value]
        command += ["sh", "-c", START, "sh", *(a if a.startswith("/") else f"{HOME}/{a}" for a in self.args), "--rune", "--inspect-socket", "/sock/rune",
                    "--realtime", "--size", "%dx%d" % self.size, "--text-scale", str(self.scale)]
        self.log = open(self.dir + "/log", "a")
        self.process = subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=self.log, stderr=self.log)
        limit = time.time() + 40
        while True:
            try:
                self.rpc("hello")
                return self
            except (Lost, FileNotFoundError, ConnectionRefusedError):
                if time.time() > limit or self.process.poll() is not None:
                    raise Lost("did not start: " + self.read_log()[-600:])
                time.sleep(0.1)

    def stop(self):
        if self.process:
            self.process.kill()
            self.process.wait()

    def read_log(self):
        return open(self.dir + "/log", errors="replace").read()

    def rpc(self, method, wait=30, **params):
        self.calls += 1
        folder = os.open(self.dir + "/sock", os.O_PATH)
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(wait)
            try:
                s.connect(f"/proc/self/fd/{folder}/rune")  # A socket's path has a length limit.
            finally:
                os.close(folder)
            s.sendall((json.dumps({"jsonrpc": "2.0", "id": self.calls, "method": method, "params": params}) + "\n").encode())
            line = s.makefile().readline()
        if not line:
            raise Lost("the inspector closed")
        reply = json.loads(line)
        if "error" in reply:
            message = str(reply["error"].get("message"))
            raise Lost(message) if "closed" in message else ValueError(message)
        return reply["result"]

    def windows(self):
        return [w.get("window") or w.get("key") for w in self.rpc("windows")["windows"]]

    def tree(self, window="main"):
        return self.rpc("tree", window=window)["tree"]

    def nodes(self, window="main"):
        found, queue = [], [self.tree(window)["accessibility"]]
        while queue:
            node = queue.pop()
            found.append(node)
            queue += reversed(node.get("children", []))
        return found

    def find(self, name=None, role=None, key=None, window="main"):
        """The nodes whose name or key is, or matches, what is asked."""
        fits = lambda want, got: want is None or (want.search(got or "") is not None if isinstance(want, re.Pattern) else want == got)
        return [n for n in self.nodes(window) if fits(name, n.get("name")) and fits(role, n.get("role")) and fits(key, n.get("key"))]

    def send(self, *events, window="main"):
        self.actions.append([window, events])
        return self.rpc("input", window=window, events=list(events), timeout=20)

    def key(self, *chords, window="main"):
        self.send(*(chord(c) for c in chords), window=window)

    def type(self, text, window="main"):
        self.send({"type": "type", "text": text, "every": 0.001}, window=window)

    def click(self, target, kind="click", window="main", **more):
        """Clicks a node, or the first one with that name."""
        if not isinstance(target, dict):
            found = [n for n in self.find(target, window=window) if n.get("actions")] or self.find(target, window=window)
            if not found:
                raise LookupError(f"nothing is called {target!r}")
            target = found[0]
        x, y = middle(target)
        self.send({"type": kind, "x": x, "y": y, **more}, window=window)

    def click_with(self, held, target, window="main"):
        """A click with keys held. RUNE reads them a frame after the release, so they stay down a moment."""
        x, y = middle(target)
        self.send({"hold": held}, {"type": "click", "x": x, "y": y, "t": 0.02}, {"hold": "", "t": 0.1}, window=window)

    def drag(self, source, target, hold="", window="main"):
        a, b = (middle(n if isinstance(n, dict) else self.find(n, window=window)[0]) for n in (source, target))
        events = [{"type": "drag", "x": a[0], "y": a[1], "dx": b[0] - a[0], "dy": b[1] - a[1], "dur": 0.2}]
        self.send(*([{"hold": hold}] if hold else []), *events, *([{"hold": "", "t": 0.3}] if hold else []), window=window)

    def snap(self, name, window="main"):
        self.rpc("snap", path=f"/sock/{name}.png", window=window)
        return f"{self.dir}/sock/{name}.png"

    def until(self, test, seconds=5):
        """The first true value of `test`, else None after `seconds`."""
        limit = time.time() + seconds
        while True:
            value = test()
            if value or time.time() > limit:
                return value or None
            time.sleep(0.05)

    def rows(self):
        return [n["name"] for n in self.nodes() if n.get("role") == "list-item" and "position" in n]

    def said(self):
        """Each status and alert text, for a look at what the user is told."""
        return [n["name"] for n in self.nodes() if n.get("role") in ("status", "alert", "dialog", "alert-dialog") and n.get("name")]


def middle(node):
    x, y, w, h = node["bounds"]
    return x + w / 2, y + h / 2


def chord(text):
    *mods, name = text.replace("++", "+plus").split("+")
    event = {"type": "key", "name": "+" if name == "plus" else " " if name == "Space" else name}
    # RUNE's name for the platform's main modifier.
    return event | {("cmd" if m == "ctrl" else m): True for m in mods}


def unlock(folder):
    for at, _, _ in os.walk(folder) if os.path.isdir(folder) else ():
        for name in os.listdir(at):
            sub = os.path.join(at, name)
            if os.path.isdir(sub) and not os.path.islink(sub):
                os.chmod(sub, 0o700)


def fixture(app, files=14):
    """Files whose content is unique, with the names that break programs."""
    os.makedirs(app.path(".local/share"), exist_ok=True)
    names = [f"file{n}.txt" for n in range(files)] + ["spaces  twice .txt", ".hidden", "é日本 🦀.md", "-rf", "a" * 251 + ".txt", "new\nline.txt",
             "docs/inside.txt", "docs/deep/er/file.txt", "pics/copy.txt", "pics/file1.txt", "quote'\"$(x)`.sh", "100%.txt", "a&b<c>.txt"]
    paths = [os.fsencode(app.path() + "/" + n) for n in names] + [os.fsencode(app.path()) + b"/bad-\xff-name"]
    for n, path in enumerate(paths):
        os.makedirs(os.path.dirname(path), exist_ok=True)
        open(path, "w").write(f"TOKEN-{n:04}-{'x' * (n * 7)}\n")
    os.makedirs(app.path("Files/empty"))
    os.symlink("nowhere", app.path("Files/broken link"))
    os.symlink("docs", app.path("Files/link to docs"))
    os.symlink(".", app.path("Files/loop"))
    os.mkfifo(app.path("Files/pipe"))
    locked = app.path("Files/locked")
    os.makedirs(locked)
    os.chmod(locked, 0)
    # A picture, a Git repository with changes, and a damaged picture.
    open(app.path("Files/pics/red.ppm"), "wb").write(b"P6 64 64 255\n" + bytes([200, 0, 0]) * 4096)
    open(app.path("Files/pics/damaged.png"), "wb").write(b"\x89PNG\r\n\x1a\n" + bytes(40))
    git = ["git", "-C", app.path("Files/docs"), "-c", "user.name=t", "-c", "user.email=t@localhost"]
    for step in (["init", "-q"], ["add", "inside.txt"], ["commit", "-qm", "x"]):
        subprocess.run(git + step, check=False, env={"PATH": "/usr/bin", "HOME": app.dir})
    shutil.make_archive(app.path("Files/packed"), "zip", app.path("Files/docs"))
    shutil.make_archive(app.path("Files/packed"), "gztar", app.path("Files/docs"))
    open(app.dir + "/other/there.txt", "w").write(f"TOKEN-{len(paths):04}-other\n")


def tokens(app):
    """The unique content that still exists, wherever Rustphin put it. Undoes a mode that keeps this reader out."""
    found, left = set(), []
    for top in (app.dir + "/home", app.dir + "/other"):
        for at, folders, names in os.walk(os.fsencode(top)):
            for name in folders:
                path = os.path.join(at, name)
                if not os.path.islink(path) and name != b"locked" and not os.access(path, os.R_OK | os.X_OK):
                    os.chmod(path, 0o700)
            for name in names:
                path = os.path.join(at, name)
                if name.startswith(b".rustphin-part-"):
                    left.append(os.fsdecode(path))
                try:
                    if stat.S_ISREG(os.lstat(path).st_mode):
                        if not os.access(path, os.R_OK):
                            os.chmod(path, 0o600)
                        with open(path, "rb") as f:
                            head = f.read(11)
                        if head.startswith(b"TOKEN-"):
                            found.add(head.decode())
                except OSError:
                    pass
    return found, left


def split(nodes):
    return any("checked" in n.get("states", []) for n in nodes if n.get("key") == "toolbar/split") or len([n for n in nodes if re.fullmatch(r"pane/\d+/status", n.get("key") or "")]) != 1


def shown_folder(nodes):
    """The host-independent path in the location bar, where it is whole and the pane is alone and plain."""
    if split(nodes) or "(administrator)" in nodes[0].get("name", ""):  # The helper cannot watch a folder.
        return None
    crumbs = [n for n in nodes if (n.get("key") or "").startswith("toolbar/crumb-")]
    if not crumbs or crumbs[0]["key"] != "toolbar/crumb-0":
        return None
    return "/" + "/".join(c["name"] for c in crumbs if c["name"] != "/")


class Walk:
    """A random user, and what must stay true whatever they do."""

    def __init__(self, seed, seconds):
        self.random, self.seconds, self.seed = random.Random(seed), seconds, seed
        size = self.random.choice([(1000, 700), (1000, 700), (1600, 900), (480, 320), (640, 480)])
        self.app = App(f"{OUT}/{seed}", size, text_scale=self.random.choice([1.0, 1.0, 1.0, 1.5]))
        fixture(self.app)
        self.settings()
        self.findings, self.seen, self.steps, self.kinds = [], set(), 0, collections.Counter()

    def settings(self):
        """Each seed starts in another look: the view, groups, panels and animations."""
        r, yes = self.random, lambda: self.random.choice(["true", "false"])
        os.makedirs(self.app.path(".config/rustphin"))
        with open(self.app.path(".config/rustphin/settings.toml"), "w") as f:
            f.write(f"""version = 3
[appearance]
text_size = "{r.choice(["normal", "large"])}"
animations = "{r.choice(["follow-kde", "full", "off"])}"
[confirm]
trash = {yes()}
[view]
mode = "{r.choice(["details", "icons", "compact", "columns"])}"
sort = "{r.choice(["name", "size", "modified", "type"])}"
descending = {yes()}
groups = {yes()}
per_folder = {yes()}
show_hidden = {yes()}
preview_panel = {yes()}
""")

    def report(self, kind, detail):
        if (kind, str(detail)[:80]) in self.seen:
            return
        self.seen.add((kind, str(detail)[:80]))
        name = f"finding{len(self.findings)}"
        try:
            self.app.snap(name)
        except (Lost, ValueError, OSError):
            pass
        self.findings.append({"kind": kind, "detail": detail, "step": self.steps, "last": self.app.actions[-6:], "picture": name})

    def act(self):
        r, app = self.random, self.app
        if r.random() < 0.08:
            return self.task()
        window = r.choice(app.windows())
        nodes = app.nodes(window)
        width, height = nodes[0]["bounds"][2:]
        risky = any(DESTRUCTIVE.search(n.get("name") or "") for n in nodes if n.get("role") == "button")
        able = [n for n in nodes if "click" in n.get("actions", []) or "context-menu" in n.get("actions", [])]
        able = [n for n in able if not AVOID.search(n.get("key") or "") and not DESTRUCTIVE.search(n.get("name") or "") and 0 <= middle(n)[0] < width and 0 <= middle(n)[1] < height]
        if sum(n.get("role") == "tab" for n in nodes) < 2:
            able = [n for n in able if not re.search(r"/close$", n.get("key") or "") and not re.match(r"Close|Quit", n.get("name") or "")]
        groups = collections.defaultdict(list)
        for n in able:
            groups[n["role"] + re.sub(r"\d.*", "", n.get("key") or "")[:14]].append(n)
        if not groups:
            return self.do("key", window, chord("Escape"))
        node = r.choice(groups[r.choice(sorted(groups))])
        x, y = middle(node)
        roll = r.random()
        if roll < 0.42:
            mods = r.choice(["", "", "", "ctrl", "shift"])
            events = [{"type": "click", "x": x, "y": y}]
            if mods:
                events = [{"hold": mods}, events[0] | {"t": 0.02}, {"hold": "", "t": 0.1}]
            self.do("click", window, *events)
        elif roll < 0.52:
            self.do("menu", window, {"type": "secondary-click", "x": x, "y": y})
        elif roll < 0.58:
            self.do("double", window, {"type": "double-click", "x": x, "y": y})
        elif roll < 0.66:
            to = middle(r.choice(able))
            self.do("drag", window, {"type": "drag", "x": x, "y": y, "dx": to[0] - x, "dy": to[1] - y, "dur": 0.15})
        elif roll < 0.72:
            self.do("type", window, {"type": "type", "text": r.choice(WORDS), "every": 0.001})
        elif roll < 0.75:
            self.do("wheel", window, {"type": "wheel", "x": x, "y": y, "dy": r.choice([-400, 400, 40])})
        elif roll < 0.77:
            self.outside()
        elif roll < 0.80 and not risky:
            safe = [k for k in KEYS if k not in ("Enter", "Tab", "shift+Tab", "Delete")]
            self.do("burst", window, *(chord(r.choice(safe)) for _ in range(r.randint(3, 8))))
        else:
            name = r.choice(KEYS)
            if not (risky and name in ("Enter", "Space")):
                self.do("key", window, chord(name))

    def task(self):
        """A whole job, as a person does it: pick entries, then do one thing with them."""
        r, app = self.random, self.app
        self.home(r.choice(["Files", "Files", "Files/docs", "Files/pics", "Other drive"]))
        rows = [n for n in app.nodes() if n.get("role") in ("list-item", "list-box-option") and "position" in n and middle(n)[1] < app.size[1] - 40]
        if not rows:
            return
        for n, row in enumerate(r.sample(rows, min(len(rows), r.choice([1, 1, 2, 4])))):
            app.click(row) if n == 0 else app.click_with("ctrl", row)
        job = r.choice(["copy", "copy", "move", "move", "trash", "trash", "duplicate", "rename", "menu", "menu", "drag", "undo", "undo"])
        self.kinds["task " + job] += 1
        if job in ("copy", "move"):
            app.key("ctrl+c" if job == "copy" else "ctrl+x")
            self.home(r.choice(["Files", "Files/docs", "Files/pics", "Files/empty", "Files/docs/deep/er", "Other drive"]))
            app.key("ctrl+v")
            self.answer()
        elif job == "trash":
            app.key("Delete")
            self.answer()
        elif job == "duplicate":
            app.key("ctrl+d")
        elif job == "rename":
            app.key("F2")
            app.key("ctrl+a")
            app.type(r.choice(["renamed", "file1.txt", "é日本", "x/y", ".dot", "a" * 256, "name.tar.gz"]))
            app.key("Enter")
            self.answer()
        elif job == "drag":
            app.drag(r.choice(rows), r.choice(rows), hold=r.choice(["", "ctrl", "shift"]))
            self.answer()
        elif job == "menu":
            app.click(r.choice(rows), "secondary-click")
            for _ in range(2):  # An entry of the menu, then one of its submenu if it has one.
                time.sleep(0.1)
                choices = [n for n in app.nodes() if n.get("role") == "menu-item" and re.search(r"compress|extract|link|copy|cut|paste|duplicate|rename|trash|zip|tar|7z|browse", n.get("name") or "", re.I)]
                if choices:
                    app.click(r.choice(choices))
            self.answer()
        for _ in range(r.choice([0, 0, 1, 3])):
            app.key(r.choice(["ctrl+z", "ctrl+z", "ctrl+shift+Z"]))

    def answer(self):
        """Presses a safe button of a question, if there is one."""
        time.sleep(0.15)
        buttons = [n for n in self.app.nodes() if n.get("role") == "button" and re.match(r"Move to|Keep both|Skip|Copy|Move|Link|Rename|Compress|Extract|Continue|Create", n.get("name") or "") and not DESTRUCTIVE.search(n["name"]) and not (n.get("key") or "").startswith("toolbar")]
        if buttons:
            self.app.click(self.random.choice(buttons))

    def home(self, folder="Files"):
        """The plain list of a folder, whatever is open."""
        for name in ("Escape", "Escape", "Escape"):
            self.app.key(name)
        self.app.key("ctrl+l")
        self.app.key("ctrl+a")
        self.app.type(HOME + "/" + folder)
        self.app.key("Enter")

    def outside(self):
        """Another program changes the folder; no content goes."""
        r, folder = self.random, self.app.path()
        self.kinds["outside"] += 1
        try:
            names = sorted(n for n in os.listdir(folder) if n.startswith("file"))
            if names and r.random() < 0.5:
                name = r.choice(names)
                os.rename(f"{folder}/{name}", f"{folder}/file moved {self.steps}")
            else:
                open(f"{folder}/outside {self.steps}", "w").close()
        except OSError:
            pass  # Rustphin moved it first.

    def do(self, kind, window, *events):
        self.kinds[kind] += 1
        began = time.time()
        self.app.send(*events, window=window)
        took = time.time() - began - 0.2 * (kind == "drag")
        if took > 1.5 and kind != "type":  # A long text takes its time.
            self.report("slow", f"{took:.1f} s for {kind}")

    def check(self, wanted, opened=None):
        app = self.app
        def settled():
            have, left = tokens(app)
            return have >= wanted and not left
        if not app.until(settled, 6):
            have, left = tokens(app)
            if wanted - have:
                self.report("content lost", sorted(wanted - have))
                wanted &= have
            if left:
                self.report("temporary file left", left)
        def agrees():
            nodes = app.nodes()
            folder = shown_folder(nodes) or (not split(nodes) and "(administrator)" not in nodes[0].get("name", "") and opened)
            if not folder or not (folder + "/").startswith(HOME + "/") or any(re.search(r"filter|search|dialog|menu", n.get("key") or "") for n in nodes if not (n.get("key") or "").startswith("toolbar")):
                return "not checked"
            rest = folder[len(HOME):]
            host = app.dir + ("/other" + rest[12:] if rest.startswith("/Other drive") else "/home" + rest)
            status = next((n["name"] for n in nodes if re.fullmatch(r"pane/\d+/status", n.get("key") or "")), "")
            counts = re.fullmatch(r"(\d+) items?(?: \(.*\))?(?:, (\d+) hidden)?", status)
            try:
                names = os.listdir(host)
            except OSError:
                return "not checked"
            if not counts:
                return "not checked"
            self.checked += 1
            total = int(counts[1]) + int(counts[2] or 0)
            self.disagreement = f"{folder}: {status!r}, {len(names)} on the disk"
            return total == len(names)
        if not app.until(agrees, 4):
            self.report("list differs from the disk", self.disagreement)
        text = app.read_log()
        for line in text.splitlines():
            if re.search(r"panicked|ERROR|RefCell|overflow", line):
                self.report("log", line[:400])
        for issue in app.rpc("a11y.audit").get("issues", []):
            self.audit[(issue["rule"], re.sub(r"\d+", "N", issue.get("key") or ""), issue["detail"][:100])] += 1

    def run(self):
        self.audit, self.restarts, self.checked, app = collections.Counter(), 0, 0, self.app
        app.start()
        wanted, _ = tokens(app)
        end = time.time() + self.seconds
        while time.time() < end and self.restarts < 40:
            try:
                self.act()
                self.steps += 1
                if self.steps % 60 == 0:
                    self.home()
                if self.steps % 15 == 0:
                    # A narrow window shortens the path, but here it is known.
                    self.check(wanted, HOME + "/Files" if self.steps % 60 == 0 else None)
            except ValueError as error:
                if "unknown window" not in str(error).lower() and "no window" not in str(error).lower():
                    self.report("inspector", str(error)[:300])
            except (Lost, OSError) as error:
                time.sleep(0.3)
                code = app.process.poll()
                if isinstance(error, TimeoutError):
                    self.report("frozen", "no answer for 30 s")
                elif code not in (None, 0):
                    self.report("ended", f"exit code {code}: {app.read_log()[-900:]}")
                app.stop()
                app.start()  # The user closed the window; the next one restores the tabs.
                self.restarts += 1
        try:
            self.check(wanted)
        except (Lost, OSError, ValueError):
            pass
        app.stop()
        result = {"seed": self.seed, "size": app.size, "text_scale": app.scale, "steps": self.steps, "restarts": self.restarts, "lists_checked": self.checked, "kinds": self.kinds, "findings": self.findings,
                  "audit": [[*k, n] for k, n in self.audit.most_common()]}
        json.dump(result, open(app.dir + "/report.json", "w"), indent=1)
        json.dump(app.actions, open(app.dir + "/actions.json", "w"))
        return result


def main(arguments):
    seconds = float(arguments[0]) if arguments else 45
    seeds = [int(a) for a in arguments[1:]] or [1, 2, 3, 4]
    if len(seeds) == 1:
        result = Walk(seeds[0], seconds).run()
        print(f"seed {result['seed']}: {result['steps']} actions, {result['restarts']} restarts, {result['lists_checked']} lists compared, {len(result['findings'])} findings")
        for f in result["findings"]:
            print(f"  step {f['step']}: {f['kind']}: {str(f['detail'])[:300]}")
        return bool(result["findings"])
    children = [subprocess.Popen([sys.executable, "-I", __file__, str(seconds), str(s)]) for s in seeds]
    return any([child.wait() for child in children])


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
