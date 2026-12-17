"""Unprivileged Qt frontend. All process selection and routing policy lives in Rust."""
import configparser
import os
import shlex
import json
import sys
from pathlib import Path
from PyQt6.QtCore import QLocale, QSettings, QSize, QProcess, QTimer, Qt, pyqtSlot
from PyQt6.QtDBus import QDBusConnection, QDBusMessage
from PyQt6.QtGui import QColor, QIcon, QPalette
from PyQt6.QtWidgets import (
    QApplication, QDialog, QHBoxLayout, QInputDialog, QLabel, QLineEdit,
    QListWidget, QListWidgetItem, QMenu, QMessageBox, QPlainTextEdit,
    QPushButton, QStyle, QSystemTrayIcon, QVBoxLayout, QWidget,
)

CLI = "/usr/local/bin/sideroute"
BUS = "io.github.attaberuku.Sideroute.Desktop"


def t(en, tr):
    return tr if QLocale.system().language() == QLocale.Language.Turkish else en


DETAILS = t("Details", "Ayrıntılar")
ADVANCED = t("Advanced options", "Gelişmiş seçenekler")
ROUTE = t("Other running apps", "Çalışan diğer uygulamalar")
EMPTY = t("Choose an app below to use Sideroute.", "Sideroute ile bağlanacak uygulamayı aşağıdan seçin.")
REMOVE = t("Using Sideroute", "Sideroute kullananlar")
PAIR = t("Pair with my server", "Sunucumla eşleştir")
WARP = t("Use Cloudflare WARP", "Cloudflare WARP kullan")
OFF = t("Clear selections and connect all apps directly", "Seçimleri temizle ve tüm uygulamaları doğrudan bağla")
REPORT = t("Troubleshooting report", "Sorun giderme raporu")
QUIT = t("Quit (apps connect directly)", "Çık (uygulamalar doğrudan bağlanır)")


def desktop_palette(app):
    """Qt 6 without a matching platform theme (notably Plasma 5) defaults to light."""
    if app.palette().window().color().lightness() < 128:
        return
    desktop = os.environ.get("XDG_CURRENT_DESKTOP", "").split(":")
    dark = False
    if "KDE" in desktop:
        config = Path(os.getenv("XDG_CONFIG_HOME") or Path.home() / ".config") / "kdeglobals"
        colors = QSettings(str(config), QSettings.Format.IniFormat)
        background = colors.value("Colors:Window/BackgroundNormal")
        if isinstance(background, list) and len(background) == 3:
            try:
                dark = QColor(*map(int, background)).lightness() < 128
            except (ValueError, OverflowError):
                pass
    elif "GNOME" in desktop:
        settings = QProcess()
        settings.start("/usr/bin/gsettings", ["get", "org.gnome.desktop.interface", "color-scheme"])
        if settings.waitForFinished(500):
            dark = b"prefer-dark" in bytes(settings.readAllStandardOutput())
        else:
            settings.kill()
    if not dark:
        return
    app.setStyle("Fusion")
    palette = app.palette()
    role = QPalette.ColorRole
    for roles, color in [
        ([role.Window, role.Button], "#2a2e32"),
        ([role.Base, role.ToolTipBase], "#1b1e20"),
        ([role.WindowText, role.Text, role.ButtonText, role.ToolTipText, role.HighlightedText], "#eff0f1"),
        ([role.PlaceholderText], "#aeb4ba"),
        ([role.Highlight], "#21699a"),
    ]:
        for item in roles:
            palette.setColor(item, QColor(color))
    for item in (role.WindowText, role.Text, role.ButtonText):
        palette.setColor(QPalette.ColorGroup.Disabled, item, QColor("#a0a6ac"))
    app.setPalette(palette)


def catalog():
    """Read visible desktop entries as data only. Never launch an Exec line."""
    roots = [os.getenv("XDG_DATA_HOME") or str(Path.home() / ".local/share"),
             *os.getenv("XDG_DATA_DIRS", "/usr/local/share:/usr/share").split(":"),
             "/var/lib/snapd/desktop", "/var/lib/flatpak/exports/share",
             str(Path.home() / ".local/share/flatpak/exports/share")]
    entries = {}
    seen = set()
    for root in dict.fromkeys(roots):
        for path in Path(root, "applications").glob("*.desktop"):
            if path.name in seen:
                continue
            seen.add(path.name)
            data = configparser.ConfigParser(interpolation=None, strict=False)
            try:
                data.read(path, encoding="utf-8")
                entry = data["Desktop Entry"]
                if entry.getboolean("Hidden", False) or entry.getboolean("NoDisplay", False):
                    continue
                name = entry.get(t("Name", "Name[tr]"), entry["Name"])
                icon = entry.get("Icon", "")
                command = shlex.split(entry.get("Exec", ""))
                keys = [path.stem, entry.get("X-Flatpak"), entry.get("X-SnapInstanceName"),
                        entry.get("StartupWMClass"), path.stem.split("_")[0]]
                if command:
                    keys.append(Path(command[0]).name)
                    keys.append(Path(command[0]).resolve().name)
                for key in filter(None, keys):
                    entries.setdefault(key.casefold(), (name, icon))
            except (KeyError, OSError, RuntimeError, ValueError, configparser.Error):
                continue
    return entries


class Programs(QListWidget):
    def keyPressEvent(self, event):
        if event.key() in (Qt.Key.Key_Return, Qt.Key.Key_Enter, Qt.Key.Key_Space):
            if self.currentItem() and not self.currentItem().isHidden() and not event.isAutoRepeat():
                self.itemClicked.emit(self.currentItem())
        else:
            super().keyPressEvent(event)


class Desktop(QWidget):
    def __init__(self):
        super().__init__()
        self.setWindowTitle("Sideroute")
        self.resize(510, 610)
        icon = QIcon(str(Path(__file__).with_name("sideroute.svg")))
        self.setWindowIcon(icon)
        self.tray = QSystemTrayIcon(icon, self)
        self.menu = QMenu(self)
        self.tray.setContextMenu(self.menu)
        self.tray.activated.connect(self.activate_tray)
        self.busy = False
        self.state = {}
        self.setStyleSheet("""
            QWidget {font-size: 14px}
            QLabel#title {font-size: 24px; font-weight: bold}
            QLabel#section {font-weight: bold; padding-top: 8px}
            QPushButton, QLineEdit {padding: 7px}
            QListWidget::item {padding: 7px}
        """)
        layout = QVBoxLayout(self)
        layout.setContentsMargins(22, 18, 22, 18)
        layout.setSpacing(9)
        header = QHBoxLayout()
        logo = QLabel()
        logo.setPixmap(icon.pixmap(44, 44))
        header.addWidget(logo)
        titles = QVBoxLayout()
        title = QLabel("Sideroute")
        title.setObjectName("title")
        titles.addWidget(title)
        self.status = QLabel(t("Checking connection…", "Bağlantı denetleniyor…"))
        self.status.setWordWrap(True)
        titles.addWidget(self.status)
        header.addLayout(titles, 1)
        details = QPushButton(DETAILS)
        details.clicked.connect(self.details)
        header.addWidget(details)
        layout.addLayout(header)
        more = QPushButton(ADVANCED)
        self.options = QMenu(more)
        more.setMenu(self.options)
        self.setup = QPushButton(WARP)
        self.setup.clicked.connect(self.warp)
        self.setup.hide()
        layout.addWidget(self.setup)
        self.active = Programs()
        self.active_title = QLabel(EMPTY)
        self.active_title.setObjectName("section")
        layout.addWidget(self.active_title)
        layout.addWidget(self.active)
        label = QLabel(ROUTE)
        label.setObjectName("section")
        layout.addWidget(label)
        self.search = QLineEdit()
        self.search.setPlaceholderText(t("Find an app…", "Uygulama ara…"))
        self.search.setClearButtonEnabled(True)
        self.search.textChanged.connect(self.filter)
        layout.addWidget(self.search)
        self.available = Programs()
        layout.addWidget(self.available, 1)
        self.hint = QLabel()
        self.hint.setWordWrap(True)
        layout.addWidget(self.hint)
        layout.addWidget(more)
        for view, title in [(self.available, ROUTE), (self.active, REMOVE)]:
            view.setAccessibleName(title)
            view.setIconSize(QSize(28, 28))
            view.itemClicked.connect(self.choose)
        self.actions = [(WARP, self.warp), (PAIR, self.pair), (REPORT, self.report),
                        (OFF, self.off), (QUIT, self.quit_direct)]
        for text, action in self.actions:
            if text == OFF:
                self.options.addSeparator()
            self.options.addAction(text, action)
        self.timer = QTimer(self)
        self.timer.timeout.connect(self.refresh)
        self.poll = QProcess(self)
        self.poll.finished.connect(self.receive)
        self.poll.errorOccurred.connect(lambda _: self.status.setText(self.poll.errorString()))
        self.task = QProcess(self)
        self.task.finished.connect(self.done)
        self.task.errorOccurred.connect(self.start_error)
        if self.tray.isSystemTrayAvailable():
            self.tray.show()
        else:
            QTimer.singleShot(10000, self.tray.show)
        self.timer.start(5000)
        self.run(["resume"])

    def activate_tray(self, reason):
        if reason == QSystemTrayIcon.ActivationReason.Trigger:
            self.present()

    @pyqtSlot()
    def present(self):
        self.showNormal()
        self.raise_()
        self.activateWindow()
        self.refresh()

    @pyqtSlot()
    def stop(self):
        QApplication.quit()

    def closeEvent(self, event):
        self.hide()
        event.ignore()

    def refresh(self):
        if not self.isVisible() and not self.tray.isSystemTrayAvailable():
            return
        if not self.busy and self.poll.state() == QProcess.ProcessState.NotRunning:
            self.poll.start(CLI, ["desktop-state"])

    def receive(self, code, _):
        data = bytes(self.poll.readAllStandardOutput())
        if self.busy:
            return
        try:
            self.render(json.loads(data))
        except (ValueError, KeyError):
            self.status.setText(t("Cannot read status. Reopen Sideroute.", "Durum okunamadı. Sideroute’u yeniden açın."))

    def render(self, state):
        provider = "Cloudflare WARP" if state["warp"] else t("My server", "Sunucum")
        status = {
            "unknown": t("Sideroute service unavailable. Run the installer again.", "Sideroute hizmetine ulaşılamıyor. Kurulumu tekrarlayın."),
            "broken": t("Some apps may be connecting directly.", "Bazı uygulamalar doğrudan bağlanıyor olabilir."),
            "unpaired": t("Choose WARP below or pair with your server in Advanced options.", "Aşağıdan WARP’ı seçin veya Gelişmiş seçenekler’den sunucunuzla eşleştirin."),
            "down": t("Ready", "Hazır") + " · " + provider,
            "waiting": t("Connecting…", "Bağlanıyor…") + " · " + provider,
            "connected": t("Connected", "Bağlı") + " · " + provider,
            "stale": t("No response. Check your connection.", "Yanıt yok. Bağlantınızı kontrol edin.") + " · " + provider,
        }[state["health"]]
        self.setup.setVisible(state["health"] == "unpaired")
        self.status.setText(status)
        self.tray.setToolTip("Sideroute · " + status)
        if state == self.state or self.menu.isVisible():
            return
        self.state = state
        self.menu.clear()
        self.menu.addAction(t("Open Sideroute", "Sideroute’u aç"), self.present)
        self.menu.addAction(status, self.present)
        self.menu.addSeparator()
        self.entries = catalog()
        for active, view in [(True, self.active), (False, self.available)]:
            apps = state["active" if active else "available"]
            if active:
                self.active_title.setText(REMOVE if apps else EMPTY)
                view.setVisible(bool(apps))
                view.setFixedHeight(6 + min(3, len(apps)) * 45)
                self.menu.addAction(self.active_title.text()).setEnabled(False)
                menu = self.menu
            else:
                menu = self.menu.addMenu(ROUTE)
                menu.addAction(self.search.placeholderText(), self.present)
            previous = view.currentRow()
            view.clear()
            rows = []
            for key, (binary, pid) in apps.items():
                alias = key.partition(":")[2].split("/")[0]
                entry = (self.entries.get(alias.casefold()) or self.entries.get(binary.casefold())
                         or self.entries.get(binary.casefold().removesuffix("-bin")))
                if not entry and not active and not key.startswith(("image:", "appimage:")):
                    continue
                fallback = binary if key.startswith(("image:", "appimage:")) else t("Other app", "Diğer uygulama")
                name, icon = entry or (fallback, "")
                rows.append((name, icon, key, pid))
            for name, icon, key, pid in sorted(rows):
                if sum(r[0] == name for r in rows) > 1:
                    name += " · " + str(1 + sum(view.item(i).text().startswith(name + " · ") for i in range(view.count())))
                if not pid:
                    name += t(" · next launch", " · sonraki açılışta")
                if not icon and pid and key.startswith(("image:", "appimage:")):
                    try:
                        mount = next(p for p in Path(f"/proc/{pid}/exe").readlink().parents
                                     if p.name.startswith(".mount_"))
                        icon = str(mount / ".DirIcon")
                    except (OSError, StopIteration):
                        pass
                picture = QIcon(icon) if icon.startswith("/") else QIcon.fromTheme(icon)
                if picture.isNull():
                    picture = self.style().standardIcon(QStyle.StandardPixmap.SP_ComputerIcon)
                item = QListWidgetItem(picture, name, view)
                item.setFlags(item.flags() & ~Qt.ItemFlag.ItemIsUserCheckable)
                item.setCheckState(Qt.CheckState.Checked if active else Qt.CheckState.Unchecked)
                args = ["forget", key] if active else ["select", key]
                item.setData(Qt.ItemDataRole.UserRole, args)
                action = menu.addAction(picture, name.replace("&", "&&"))
                action.setCheckable(True)
                action.setChecked(active)
                action.triggered.connect(lambda checked=False, a=args: self.run(a))
            if previous >= 0:
                view.setCurrentRow(min(previous, view.count() - 1))
        self.filter()
        self.menu.addSeparator()
        for text, action in self.actions:
            self.menu.addAction(text, action)

    def filter(self):
        visible = False
        for i in range(self.available.count()):
            item = self.available.item(i)
            item.setHidden(self.search.text().casefold() not in item.text().casefold())
            visible |= not item.isHidden()
        self.hint.setText(t("No matches. Try another name.", "Sonuç yok. Başka bir ad deneyin.")
                          if self.search.text() else t("Open an app to see it here.", "Açtığınız uygulamalar burada görünür."))
        self.hint.setVisible(not visible)

    def choose(self, item):
        self.run(item.data(Qt.ItemDataRole.UserRole))

    def off(self):
        self.run(["off"])

    def quit_direct(self):
        self.run(["pause"], after=self.stop)

    def details(self):
        dialog = QDialog(self)
        dialog.setWindowTitle(DETAILS)
        dialog.resize(760, 530)
        layout = QVBoxLayout(dialog)
        title = QLabel(t("Processes and connections · routing policy",
                         "Süreçler ve bağlantılar · yönlendirme kuralları"))
        title.setObjectName("section")
        layout.addWidget(title)
        view = QPlainTextEdit()
        view.setReadOnly(True)
        layout.addWidget(view)
        options = QPushButton(ADVANCED)
        menu = QMenu(options)
        for text, action in self.actions[:3]:
            menu.addAction(text, action)
        options.setMenu(menu)
        layout.addWidget(options)
        process = QProcess(dialog)

        def update():
            data = bytes(process.readAllStandardOutput()).decode(errors="replace")
            scroll = view.verticalScrollBar()
            pos = scroll.value()
            view.setPlainText(data.strip() or t("No data available.", "Veri yok."))
            scroll.setValue(pos)

        def refresh():
            if process.state() == QProcess.ProcessState.NotRunning:
                process.start(CLI, ["status", "--verbose"])

        process.finished.connect(update)
        timer = QTimer(dialog)
        timer.timeout.connect(refresh)
        timer.start(3000)
        refresh()
        dialog.exec()
        timer.stop()
        process.kill()
        dialog.deleteLater()

    def report(self):
        self.run(["report"], after=self.show_report)

    def show_report(self):
        dialog = QDialog(self)
        dialog.setWindowTitle(REPORT)
        dialog.resize(550, 400)
        view = QPlainTextEdit()
        view.setReadOnly(True)
        report = bytes(self.task.readAllStandardOutput()).decode(errors="replace")
        if t(False, True):
            for en, tr in {
                "Provider:": "Sağlayıcı:", "Tunnel:": "Tünel:", "server": "sunucu",
                "Tunneled processes": "Tüneldeki süreçler", "traffic:": "trafik:",
                "received": "alındı", "sent": "gönderildi", "policy:": "ilke:",
                "installed": "kurulu", "missing": "eksik", "unpaired": "eşleştirilmedi",
                "connected": "bağlı", "waiting": "bekleniyor", "down": "kapalı",
                "unknown": "bilinmiyor", "broken": "kesildi", "stale": "yanıt yok",
                "NSS resolve module configured": "NSS resolve modülü yapılandırılmış",
                "system lookups may bypass tunnel": "sistem sorguları tüneli atlayabilir",
                "Direct HTTPS": "Doğrudan HTTPS", "Tunnel HTTPS": "Tünel üzerinden HTTPS",
                "OK, IP masked": "Başarılı, IP gizli", "Same exit IP": "Çıkış IP’si aynı",
                "no answer": "yanıt yok", "true": "evet", "false": "hayır",
                "skipped (select an app first)": "atlandı (önce bir uygulama seçin)",
            }.items():
                report = report.replace(en, tr)
        view.setPlainText(report)
        layout = QVBoxLayout(dialog)
        layout.addWidget(view)
        copy = QPushButton(t("Copy report", "Raporu kopyala"))
        copy.clicked.connect(lambda: QApplication.clipboard().setText(view.toPlainText()))
        layout.addWidget(copy)
        dialog.exec()

    def pair(self):
        code, ok = QInputDialog.getText(self, PAIR, t("Paste the pairing code from your server.", "Sunucunuzdaki eşleştirme kodunu yapıştırın."),
                                        QLineEdit.EchoMode.Password)
        if ok and code.strip():
            self.run(["/usr/local/bin/sideroute-helper", "pair"], code.strip())

    def warp(self):
        self.run(["/usr/local/bin/sideroute-helper", "pair"], "warp")

    def run(self, args, secret=None, after=None):
        if self.busy:
            return
        self.busy = True
        self.after = after
        self.setEnabled(False)
        self.menu.setEnabled(False)
        self.status.setText(t("Working…", "İşlem sürüyor…"))
        self.task.start("/usr/bin/pkexec" if secret else CLI, args)
        if secret:
            self.task.write(secret.encode())
        self.task.closeWriteChannel()

    def start_error(self, err):
        if err == QProcess.ProcessError.FailedToStart:
            self.done(1, None)

    def done(self, code, _):
        self.busy = False
        self.setEnabled(True)
        self.menu.setEnabled(True)
        err = bytes(self.task.readAllStandardError()).decode(errors="replace").strip()
        self.refresh()
        if code or err:
            box = QMessageBox(self)
            box.setWindowTitle(t("Sideroute warning", "Sideroute uyarısı"))
            box.setTextFormat(Qt.TextFormat.PlainText)
            box.setText(t("Action failed. Check your connection. For a troubleshooting report, open Advanced options.",
                          "İşlem başarısız oldu. Bağlantınızı kontrol edin. Sorun giderme raporu için Gelişmiş seçenekler’i açın."))
            box.setDetailedText(err)
            box.exec()
        elif self.after:
            self.after()


def main():
    app = QApplication(sys.argv)
    app.setApplicationName("Sideroute")
    app.setDesktopFileName("sideroute")
    app.setQuitOnLastWindowClosed(False)
    bus = QDBusConnection.sessionBus()
    stopping = "--stop" in sys.argv
    if stopping or (bus.isConnected() and not bus.registerService(BUS)):
        if stopping or "--login" not in sys.argv:
            bus.call(QDBusMessage.createMethodCall(BUS, "/", "", "stop" if stopping else "present"))
        return
    desktop_palette(app)
    window = Desktop()
    bus.registerObject("/", window, QDBusConnection.RegisterOption.ExportAllSlots)
    if "--login" not in sys.argv:
        window.present()
    sys.exit(app.exec())


if __name__ == "__main__":
    main()
