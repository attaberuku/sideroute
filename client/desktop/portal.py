"""Desktop-owned shortcuts on Wayland. Only display confirmed triggers."""
from uuid import uuid4

from gi.repository import Gio, GLib

NAME = "org.freedesktop.portal.Desktop"
PATH = "/org/freedesktop/portal/desktop"
API = "org.freedesktop.portal.GlobalShortcuts"
ID = "sideroute-choose"
V = GLib.Variant


class Portal:
    def __init__(self, window, t, changed, enabled):
        self.window = window
        self.changed = changed
        self.enabled = enabled
        try:
            self.bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        except GLib.Error as exc:
            raise OSError("No session bus") from exc
        self.session = None
        self.current = ""
        self.pending = False
        self.description = t("Choose an app in Sideroute", "Sideroute’ta uygulama seç")
        self.failed = t("Your desktop didn’t confirm a shortcut. Try again in Advanced options.",
                        "Masaüstün bir kısayol onaylamadı. Gelişmiş seçeneklerden tekrar dene.")
        # The launcher runs under Python. Register its desktop file on the
        # GIO connection before the first portal call so grants are per-app.
        self.call("org.freedesktop.host.portal.Registry", PATH, "Register",
                  V("(sa{sv})", ("sideroute", {})))
        version = self.call("org.freedesktop.DBus.Properties", PATH, "Get", V("(ss)", (API, "version")))
        if version[0] < 2:
            raise OSError("ConfigureShortcuts unavailable")
        for signal in ("Activated", "ShortcutsChanged"):
            self.bus.signal_subscribe(NAME, API, signal, PATH, None, 0, self.signal)
        self.bus.signal_subscribe("org.freedesktop.DBus", "org.freedesktop.DBus", "NameOwnerChanged",
                                  "/org/freedesktop/DBus", NAME, 0, self.owner_changed)
        self.bus.signal_subscribe(NAME, "org.freedesktop.portal.Session", "Closed", None, None, 0, self.signal)

    def owner_changed(self, bus, sender, path, interface, signal, args):
        self.session = None
        self.current = ""
        self.pending = False
        self.changed()
        if args[2]:
            try:
                self.call("org.freedesktop.host.portal.Registry", PATH, "Register",
                          V("(sa{sv})", ("sideroute", {})))
                if self.enabled():
                    self.bind("restore")
            except OSError:
                self.failure()

    def call(self, iface, path, method, args):
        try:
            return self.bus.call_sync(NAME, path, iface, method, args, None, 0, 1500, None)
        except GLib.Error as exc:
            raise OSError(method) from exc

    def request(self, method, args, done):
        # Subscribe before issuing the request. Some portals reply immediately.
        token = "sr" + uuid4().hex
        sender = self.bus.get_unique_name()[1:].replace(".", "_")
        path = PATH + "/request/" + sender + "/" + token

        def response(bus, sender, path, interface, signal, args):
            bus.signal_unsubscribe(subscription)
            status, result = args.unpack()
            if status:
                self.failure()
            else:
                try:
                    done(result)
                except (KeyError, OSError):
                    self.failure()

        subscription = self.bus.signal_subscribe(NAME, "org.freedesktop.portal.Request", "Response",
                                                  path, None, 0, response)
        try:
            if self.call(API, PATH, method, args(V("s", token)))[0] != path:
                raise OSError(method)
        except OSError:
            self.bus.signal_unsubscribe(subscription)
            raise

    def bind(self, key):
        if self.pending:
            return
        if not key:
            if self.session:
                self.call("org.freedesktop.portal.Session", self.session, "Close", None)
            self.session = None
            self.current = ""
            self.changed()
            return
        if self.session:
            self.call(API, PATH, "ConfigureShortcuts", V("(osa{sv})", (self.session, "", {})))
            return
        self.pending = True
        self.changed()

        def created(result):
            self.session = result["session_handle"]
            props = {"description": V("s", self.description)}
            if key != "restore":
                mods = {"Meta": "LOGO", "Ctrl": "CTRL", "Shift": "SHIFT", "Alt": "ALT"}
                trigger = "+".join(mods.get(k, k.lower() if len(k) == 1 else k) for k in key.split("+"))
                props["preferred_trigger"] = V("s", trigger)
            self.request("BindShortcuts", lambda token: V("(oa(sa{sv})sa{sv})",
                         (self.session, [(ID, props)], "", {"handle_token": token})), self.bound)

        try:
            self.request("CreateSession", lambda token: V("(a{sv})", ({"handle_token": token,
                         "session_handle_token": V("s", "sr" + uuid4().hex)},)), created)
        except OSError:
            self.failure()

    def failure(self):
        self.pending = False
        try:
            self.bind("")
        except OSError:
            self.session = None
            self.current = ""
            self.changed()
        self.window.notice.setText(self.failed)
        self.window.notice.show()

    def bound(self, result):
        self.pending = False
        self.update(result["shortcuts"])
        if not self.current:
            self.failure()

    def update(self, shortcuts):
        self.current = next((opt.get("trigger_description", "") for name, opt in shortcuts if name == ID), "")
        self.changed()
        if self.current and self.window.notice.text() == self.failed:
            self.window.notice.hide()

    def signal(self, bus, sender, path, interface, signal, args):
        if signal == "Closed":
            if path == self.session:
                self.session = None
                self.current = ""
                self.changed()
        elif args[0] == self.session:
            if signal == "ShortcutsChanged":
                self.update(args.unpack()[1])
            elif args[1] == ID:
                self.window.find_from_tray()
