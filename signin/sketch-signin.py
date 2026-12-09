"""sketch-signin: the sign-in page of a cloud provider, and nothing else.

The installer runs `rclone authorize`, which serves a local address that
sends the browser on to the provider's sign-in page and takes the answer
back. This program shows that page full screen, in a web view that

  * opens top-level pages only on the --allow hosts (a host matches an entry
    when it is the entry or one of its subdomains) over https, and on
    127.0.0.1 (rclone's local address) over http;
  * keeps no cookies or storage: the session ends with the program;
  * refuses downloads, new windows (an allowed one opens in place) and every
    permission request (camera, location, notifications, ...);
  * has a Cancel button and Escape, which end it with exit status 1.

It ends with status 0 a moment after the provider has sent the browser back
to 127.0.0.1 with an answer, so the installer and rclone can go on.

Usage: sketch-signin [--title TEXT] --allow HOST... URL
"""

import argparse
import ctypes
import os
import sys
from urllib.parse import parse_qs, urlsplit


def drop_capabilities():
    """Start again without capabilities.

    A login session may hand its programs an ambient capability (logind
    gives local sessions CAP_WAKE_ALARM). WebKit's sandbox, bubblewrap,
    refuses to start in a process that has capabilities but is not set-uid.
    Clearing the ambient set and starting this program again leaves it with
    none: a program that is started gets only the ambient set.
    """
    with open("/proc/self/status") as f:
        eff = next((int(l.split()[1], 16) for l in f if l.startswith("CapEff:")), 0)
    if eff == 0:
        return
    if os.environ.get("SKETCH_SIGNIN_DROPPED") == "1":
        # Already started again and still holding some: let WebKit say why.
        return
    libc = ctypes.CDLL(None, use_errno=True)
    PR_CAP_AMBIENT, PR_CAP_AMBIENT_CLEAR_ALL = 47, 4
    if libc.prctl(PR_CAP_AMBIENT, PR_CAP_AMBIENT_CLEAR_ALL, 0, 0, 0) != 0:
        return
    os.environ["SKETCH_SIGNIN_DROPPED"] = "1"
    os.execv(sys.executable, [sys.executable, *sys.argv])


drop_capabilities()

import gi  # noqa: E402

gi.require_version("Gdk", "4.0")
gi.require_version("Gtk", "4.0")
gi.require_version("WebKit", "6.0")
from gi.repository import Gdk, GLib, Gtk, WebKit  # noqa: E402

LOCAL = "127.0.0.1"

CSS = """
window, .bar { background: #EEF3F6; color: #1D3557; }
.bar { border-bottom: 2px solid #1D3557; padding: 8px 16px; }
.title { font-family: "Barlow Condensed"; font-weight: 700; font-size: 20px; letter-spacing: 1px; }
.host { font-family: "B612 Mono"; font-size: 13px; color: rgba(29, 53, 87, 0.6); }
.note { font-family: "B612 Mono"; font-size: 13px; color: #D1361B; }
.done { font-family: "B612 Mono"; font-size: 13px; color: #2F7D5B; }
button {
  font-family: "Barlow Condensed"; font-size: 16px; letter-spacing: 1px;
  background: #EEF3F6; color: #1D3557; border: 1.5px solid #1D3557;
  border-radius: 0; padding: 4px 18px; box-shadow: none;
}
button:hover { background: #E2EAF0; }
"""


def allowed(uri, hosts):
    """Whether the browser may show `uri` as its page."""
    try:
        parts = urlsplit(uri)
    except ValueError:
        return False
    host = (parts.hostname or "").lower()
    if parts.scheme == "http":
        return host == LOCAL
    if parts.scheme != "https":
        # about:blank is where a web view starts; nothing else is needed.
        return uri == "about:blank"
    return any(host == h or host.endswith("." + h) for h in hosts)


def answered(uri):
    """Whether `uri` is rclone's local address with the provider's answer."""
    parts = urlsplit(uri)
    if parts.hostname != LOCAL:
        return False
    query = parse_qs(parts.query)
    return "code" in query or "error" in query


class SignIn(Gtk.Application):
    def __init__(self, args):
        super().__init__(application_id=None)
        self.args = args
        self.hosts = [h.lower().strip(".") for h in args.allow if h != LOCAL]
        self.status = 1
        self.finished = False

    def do_activate(self):
        provider = Gtk.CssProvider()
        provider.load_from_string(CSS)
        Gtk.StyleContext.add_provider_for_display(
            Gdk.Display.get_default(), provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
        )

        win = Gtk.ApplicationWindow(application=self, title=self.args.title)
        self.win = win

        title = Gtk.Label(label=self.args.title.upper(), xalign=0)
        title.add_css_class("title")
        self.host = Gtk.Label(label="", xalign=0, ellipsize=3)
        self.host.add_css_class("host")
        self.note = Gtk.Label(label="", xalign=0, ellipsize=3)
        self.note.add_css_class("note")
        left = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2, hexpand=True)
        left.append(title)
        left.append(self.host)
        left.append(self.note)
        cancel = Gtk.Button(label="CANCEL")
        cancel.set_valign(Gtk.Align.CENTER)
        cancel.connect("clicked", lambda _b: self.end(1))
        bar = Gtk.Box(spacing=16)
        bar.add_css_class("bar")
        bar.append(left)
        bar.append(cancel)

        session = WebKit.NetworkSession.new_ephemeral()
        view = WebKit.WebView(network_session=session, vexpand=True)
        settings = view.get_settings()
        settings.set_enable_developer_extras(False)
        settings.set_javascript_can_open_windows_automatically(False)
        settings.set_enable_webaudio(False)
        settings.set_enable_webgl(False)
        settings.set_enable_media(False)
        view.connect("decide-policy", self.on_policy)
        view.connect("permission-request", self.on_permission)
        view.connect("load-changed", self.on_load)
        view.connect("web-process-terminated", lambda *_: self.end(3))
        session.connect("download-started", self.on_download)
        self.view = view

        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        box.append(bar)
        box.append(view)
        win.set_child(box)

        keys = Gtk.EventControllerKey()
        keys.connect("key-pressed", self.on_key)
        win.add_controller(keys)
        win.connect("close-request", lambda _w: (self.end(1), True)[1])

        win.fullscreen()
        win.present()
        view.load_uri(self.args.url)

    def end(self, status):
        if self.finished:
            return
        self.finished = True
        self.status = status
        self.quit()

    def block(self, uri):
        host = urlsplit(uri).hostname or uri
        self.note.set_label(f"Blocked: {host} is not part of this sign-in.")

    def on_policy(self, _view, decision, kind):
        T = WebKit.PolicyDecisionType
        if kind == T.NAVIGATION_ACTION:
            uri = decision.get_navigation_action().get_request().get_uri()
            # Frames inside the page (captchas, sign-in widgets) are checked
            # by the provider; the page itself is checked on its response.
            if uri.split(":", 1)[0] not in ("https", "http", "about", "data", "blob"):
                self.block(uri)
                decision.ignore()
                return True
            return False
        if kind == T.NEW_WINDOW_ACTION:
            uri = decision.get_navigation_action().get_request().get_uri()
            decision.ignore()
            if allowed(uri, self.hosts):
                self.view.load_uri(uri)
            else:
                self.block(uri)
            return True
        if kind == T.RESPONSE:
            if not decision.is_mime_type_supported():
                decision.ignore()
                self.note.set_label("Blocked: a download.")
                return True
            if decision.is_main_frame_main_resource():
                uri = decision.get_request().get_uri()
                if not allowed(uri, self.hosts):
                    self.block(uri)
                    decision.ignore()
                    return True
            return False
        return False

    def on_permission(self, _view, request):
        request.deny()
        return True

    def on_download(self, _session, download):
        download.cancel()
        self.note.set_label("Blocked: a download.")

    def on_load(self, view, event):
        uri = view.get_uri() or ""
        if event == WebKit.LoadEvent.COMMITTED:
            parts = urlsplit(uri)
            secure = "https" if parts.scheme == "https" else parts.scheme
            self.host.set_label(f"{secure} · {parts.hostname or ''}")
            self.note.set_label("")
        if event == WebKit.LoadEvent.FINISHED and answered(uri):
            self.note.remove_css_class("note")
            self.note.add_css_class("done")
            self.note.set_label("Signed in. Returning to the installer.")
            GLib.timeout_add(1200, lambda: self.end(0))

    def on_key(self, _ctrl, keyval, _code, _state):
        if keyval == Gdk.KEY_Escape:
            self.end(1)
            return True
        return False


def main():
    p = argparse.ArgumentParser(description="Show a cloud provider's sign-in page.")
    p.add_argument("--title", default="Sign in")
    p.add_argument("--allow", action="append", default=[], metavar="HOST")
    p.add_argument("url")
    args = p.parse_args()
    if not allowed(args.url, [h.lower() for h in args.allow]):
        print(f"sketch-signin: {args.url} is not an allowed address", file=sys.stderr)
        return 2
    app = SignIn(args)
    app.run([])
    return app.status


if __name__ == "__main__":
    sys.exit(main())
