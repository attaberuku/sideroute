"""Global shortcut backends. KGlobalAccel owns the Plasma setting."""
import os
from pathlib import Path

from PyQt6.QtCore import QMetaType, Qt, QTimer, pyqtSlot
from PyQt6.QtDBus import QDBusArgument, QDBusConnection, QDBusMessage
from PyQt6.QtGui import QKeySequence
from PyQt6.QtWidgets import QLabel, QPushButton, QRadioButton, QHBoxLayout

RECOMMENDED = "Meta+Alt+V"
CONFIG = Path(os.getenv("XDG_CONFIG_HOME") or Path.home() / ".config") / "sideroute"
PREF = CONFIG / "shortcut"


def save(text):
    CONFIG.mkdir(parents=True, exist_ok=True)
    tmp = PREF.with_suffix(".tmp")
    tmp.write_text(text or "none", encoding="utf-8")
    tmp.replace(PREF)


def valid(text):
    parts = text.split("+")
    mods, key = set(parts[:-1]), parts[-1]
    if not mods.intersection(("Ctrl", "Alt", "Meta")) or mods - {"Ctrl", "Alt", "Meta", "Shift"}:
        return False
    return (len(mods) == len(parts) - 1 and
            (len(key) == 1 and key in "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
             or key in {f"F{i}" for i in range(1, 12)}) and
            text not in {"Alt+F4", "Meta+L", "Meta+V", "Alt+F2", "Alt+F3"} and
            not ({"Ctrl", "Alt"} <= mods and key.startswith("F") and len(key) > 1))


def dbus(service, path, interface, method, *args):
    msg = QDBusMessage.createMethodCall(service, path, interface, method)
    msg.setArguments(list(args))
    reply = QDBusConnection.sessionBus().call(msg, timeout=750)
    if reply.type() == QDBusMessage.MessageType.ErrorMessage:
        raise OSError(reply.errorMessage())
    return reply.arguments()[0] if reply.arguments() else None


def accel(method, *args):
    return dbus("org.kde.kglobalaccel", "/kglobalaccel", "org.kde.KGlobalAccel", method, *args)


def identity():
    return QDBusArgument(["kwin", "SiderouteToggle", "", ""], QMetaType.Type.QStringList.value)


class Plasma:
    # Keep the existing action identity, including when the user disabled it.
    def read(self):
        if not dbus("org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting", "isScriptLoaded", "sideroute"):
            raise OSError("KWin script unavailable")
        keys = accel("shortcutKeys", identity())
        return [QKeySequence(*key) for key, in keys if any(key)]

    @property
    def current(self):
        return ", ".join(seq.toString() for seq in self.read())

    def change(self, text, probe=False):
        original = self.read()
        wanted = [QKeySequence(text)] if text else []
        if original == wanted:
            return True
        if wanted:
            code = wanted[0][0].toCombined()
            if wanted[0] not in original and not accel("isGlobalShortcutAvailable", code, ""):
                return False
        if probe:
            return True
        # Do not discard additional bindings set in System Settings.
        if len(original) > 1 or any(seq.count() != 1 for seq in original):
            raise OSError("Edit multiple shortcuts in System Settings")
        def apply(keys):
            values = QDBusArgument()
            values.beginArray(QMetaType.Type.Int.value)
            for key in keys:
                values.add(key[0].toCombined())
            values.endArray()
            accel("setForeignShortcut", identity(), values)
        apply(wanted)
        if self.read() != wanted:
            apply(original)
            return False
        return True


class Recorder(QPushButton):
    def __init__(self, label, done, plasma):
        super().__init__(label)
        self.done = done
        self.plasma = plasma
        self.modifier = False
        self.listening = False

    def start(self):
        self.stop()
        self.listening = True
        self.modifier = False
        self.setFocus()
        self.grabKeyboard()
        if self.plasma:
            # KWin can consume a reserved key before it reaches the Wayland
            # client. Observe only the fact that a shortcut fired while
            # recording. Never disable shortcuts across the desktop.
            QDBusConnection.sessionBus().connect("org.kde.kglobalaccel", "",
                "org.kde.kglobalaccel.Component", "globalShortcutPressed", self.taken)

    @pyqtSlot()
    def taken(self):
        if self.listening:
            self.stop()
            self.done(False)

    def stop(self):
        if self.listening:
            self.listening = False
            self.releaseKeyboard()
            if self.plasma:
                QDBusConnection.sessionBus().disconnect("org.kde.kglobalaccel", "",
                    "org.kde.kglobalaccel.Component", "globalShortcutPressed", self.taken)

    def focusOutEvent(self, event):
        # The compositor may move focus before the corresponding D-Bus
        # signal is delivered. Give it a turn before cancelling recording.
        if self.listening:
            self.lost_with_modifier = self.modifier
            QTimer.singleShot(200, self.cancel)
        super().focusOutEvent(event)

    def cancel(self):
        if self.listening and not self.hasFocus():
            self.stop()
            self.done(False if self.plasma and self.lost_with_modifier else None)

    def keyPressEvent(self, event):
        if not self.listening:
            return super().keyPressEvent(event)
        # KWin may deliver both modifier releases before a reserved chord
        # switches focus. Keep this information for this recording only.
        self.modifier |= bool(event.modifiers())
        if event.isAutoRepeat() or event.key() in (Qt.Key.Key_Meta, Qt.Key.Key_Control, Qt.Key.Key_Alt,
                                                  Qt.Key.Key_AltGr, Qt.Key.Key_Shift):
            return
        self.stop()
        if event.key() == Qt.Key.Key_Escape:
            self.done(None)
        else:
            self.done(QKeySequence(event.keyCombination()).toString())


class Shortcut:
    def __init__(self, window, t, kde):
        self.window = window
        self.t = t
        self.backend = None
        self.portal = None
        self.action = None
        self.ask = not PREF.exists()
        self.title = t("VPN shortcut", "VPN kısayolu")
        self.conflict = t("This shortcut is already in use. Try another combination.",
                          "Bu kısayol kullanımda. Başka bir tuş birleşimi dene.")
        self.failure = t("Couldn’t change the shortcut. Check your keyboard settings.",
                         "Kısayol değiştirilemedi. Klavye ayarlarını kontrol et.")
        self.error = ""
        if kde:
            self.backend = Plasma()
        elif os.getenv("XDG_SESSION_TYPE") == "x11" and not os.getenv("WAYLAND_DISPLAY"):
            try:
                from x11 import X11
                self.backend = X11(window, self.activated)
                window.destroyed.connect(self.backend.close)
                text = PREF.read_text(encoding="utf-8").strip() if not self.ask else ""
                if text and text != "none" and (not valid(text) or not self.backend.change(text)):
                    self.error = self.conflict
            except (OSError, ImportError, AttributeError, UnicodeError):
                self.backend = None
        elif os.getenv("XDG_SESSION_TYPE") == "wayland":
            try:
                from portal import Portal
                self.portal = self.backend = Portal(window, t, self.sync, (CONFIG / "portal").is_file)
            except (ImportError, OSError):
                pass
        if self.backend:
            self.action = window.options.addAction(self.title, self.edit)
            window.options.aboutToShow.connect(self.sync)
        self.sync()
        if self.portal and (CONFIG / "portal").is_file():
            self.portal.bind("restore")

    def activated(self, pid):
        if pid and pid != os.getpid():
            self.window.run(["toggle", str(pid)])
        else:
            self.window.find_from_tray()

    def sync(self):
        try:
            current = self.backend.current if self.backend else ""
            ready = self.backend is not None
        except OSError:
            current, ready = "", False
        label = self.window.shortcut
        label.setTextFormat(Qt.TextFormat.PlainText)
        label.setText(label.fontMetrics().elidedText(current.replace("+", " + "), Qt.TextElideMode.ElideRight, 183))
        label.setToolTip((self.portal.description if self.portal else
                          self.t("Switch the active app", "Etkin uygulama için aç veya kapat")) + " · " + current)
        label.setVisible(bool(current) and not self.window.compact)
        if self.action:
            self.action.setEnabled(not self.portal or not self.portal.pending)
            self.action.setVisible(ready)
            self.action.setText(self.title + ("   " + current.replace("&", "&&") if current else "…"))
        if self.portal and current and not (CONFIG / "portal").exists():
            try:
                CONFIG.mkdir(parents=True, exist_ok=True)
                (CONFIG / "portal").touch(exist_ok=False)
            except FileExistsError:
                pass
            except OSError:
                self.error = self.failure
        if ready and self.ask and self.window.isVisible():
            self.ask = False
            try:
                save("")
            except OSError:
                self.error = self.failure
            if not current:
                QTimer.singleShot(0, lambda: self.edit(True))

    def edit(self, first=False):
        t = self.t
        try:
            current = self.backend.current
        except OSError:
            self.sync()
            return
        dialog, layout = self.window.dialog(self.title, 470)
        prompt = QLabel(t("These keys turn the VPN on or off for the app you’re using.",
                          "Bu tuşlar o anda kullandığın uygulama için VPN’i açıp kapatır."))
        if self.portal:
            prompt.setText(t("Open Sideroute to choose an app. Your desktop confirms the shortcut.",
                             "Uygulama seçmek için Sideroute’u aç. Kısayolu masaüstünde onayla."))
        prompt.setWordWrap(True)
        layout.addWidget(prompt)
        recommended = QRadioButton(RECOMMENDED + t("  (recommended)", "  (önerilen)"))
        custom = QRadioButton(t("My own shortcut", "Kendi kısayolum"))
        none = QRadioButton(t("No shortcut", "Kısayol kullanma"))
        layout.addWidget(recommended)
        line = QHBoxLayout()
        line.addWidget(custom)
        line.addStretch()
        choice = current if current and current != RECOMMENDED else ""
        record = t("Choose keys", "Tuşları seç")
        hint = t("You can change this later in Advanced options.", "Daha sonra Gelişmiş seçeneklerden değiştirebilirsin.")
        message = QLabel(hint)
        message.setWordWrap(True)
        message.setMinimumHeight(40)
        confirm = QPushButton(t("Continue", "Devam et") if first else t("Save", "Kaydet"))
        confirm.setObjectName("primary")
        confirm.setDefault(True)

        def change(text, probe=False):
            try:
                if self.portal:
                    if not probe:
                        self.portal.bind(text)
                        if not text:
                            (CONFIG / "portal").unlink(missing_ok=True)
                    return True
                if isinstance(self.backend, Plasma):
                    ok = self.backend.change(text, probe)
                else:
                    ok = self.backend.change(text, save, probe)
                if not ok:
                    message.setText(self.conflict)
                return ok
            except OSError:
                message.setText(self.failure)
                return False

        def captured(text):
            nonlocal choice
            if text is None:
                message.setText(hint)
            elif text is False:
                choice = ""
                message.setText(self.conflict)
            elif not valid(text):
                choice = ""
                message.setText(t("Use Ctrl, Alt or Meta with a letter, digit or F1–F11. Avoid system shortcuts.",
                                  "Ctrl, Alt veya Meta ile bir harf, rakam ya da F1–F11 kullan. Sistem kısayollarından kaçın."))
            elif change(text, True):
                choice = text
                message.setText(hint)
            else:
                choice = ""
            button.setText(choice or record)
            confirm.setEnabled(bool(choice))

        button = Recorder(choice or record, captured, isinstance(self.backend, Plasma))
        button.setAutoDefault(False)
        line.addWidget(button)
        layout.addLayout(line)
        layout.addWidget(none)
        layout.addWidget(message)
        footer = QHBoxLayout()
        footer.addStretch()
        cancel = QPushButton(t("Back", "Geri"))
        cancel.clicked.connect(dialog.reject)
        footer.addWidget(cancel)
        footer.addWidget(confirm)
        layout.addLayout(footer)

        def start():
            custom.setChecked(True)
            message.setText(t("Press the keys together. Esc cancels.", "Tuşlara birlikte bas. Esc ile vazgeç."))
            button.setText(t("Press keys…", "Tuşlara bas…"))
            confirm.setEnabled(False)
            button.start()

        def selected():
            button.stop()
            button.setText(choice or record)
            message.setText(hint)
            confirm.setEnabled(none.isChecked() or change(RECOMMENDED, True))

        if self.portal and current:
            recommended.hide()
            button.hide()
            custom.setText(t("Change in keyboard settings…", "Klavye ayarlarından değiştir…"))
            custom.clicked.connect(lambda: confirm.setEnabled(True))
            choice = current
        else:
            custom.clicked.connect(start)

        def submit():
            value = RECOMMENDED if recommended.isChecked() else choice if custom.isChecked() else ""
            if change(value):
                if self.window.notice.text() in (self.conflict, self.failure):
                    self.window.notice.hide()
                dialog.accept()
            self.sync()

        button.clicked.connect(start)
        recommended.clicked.connect(selected)
        none.clicked.connect(selected)
        confirm.clicked.connect(submit)
        dialog.finished.connect(lambda _: button.stop())
        if self.portal and current:
            custom.setChecked(True)
        elif first or current == RECOMMENDED:
            recommended.setChecked(True)
        else:
            (custom if current else none).setChecked(True)
        if recommended.isChecked():
            selected()
        dialog.setMinimumWidth(min(454, self.window.screen().availableGeometry().width() - 32))
        dialog.adjustSize()
        dialog.open()
        confirm.setFocus()
