"""Unprivileged Qt frontend. All process selection and routing policy lives in Rust."""
import json
import sys
from pathlib import Path
from PyQt6.QtCore import QLocale, QProcess, QTimer, Qt, pyqtSlot
from PyQt6.QtDBus import QDBusConnection, QDBusMessage
from PyQt6.QtGui import QIcon
from PyQt6.QtWidgets import (
    QApplication, QDialog, QHBoxLayout, QInputDialog, QLabel, QLineEdit,
    QListWidget, QListWidgetItem, QMenu, QMessageBox, QPlainTextEdit,
    QPushButton, QSystemTrayIcon, QVBoxLayout, QWidget,
)

CLI = "/usr/local/bin/sideroute"
BUS = "io.github.attaberuku.Sideroute.Desktop"


def t(en, tr):
    return tr if QLocale.system().language() == QLocale.Language.Turkish else en


ROUTE = t("Route a running program", "Çalışan bir programı tünele al")
EMPTY = t("No programs in the tunnel", "Tünelde program yok")
REMOVE = t("In the tunnel (click to remove)", "Tünelde (çıkarmak için tıkla)")
PAIR = t("Pair with my server", "Sunucumla eşleştir")
WARP = t("Use Cloudflare WARP", "Cloudflare WARP kullan")
OFF = t("Route all programs directly", "Tüm programları doğrudan bağla")
REPORT = t("Troubleshooting report", "Sorun giderme raporu")
QUIT = t("Quit (programs connect directly)", "Çık (programlar doğrudan bağlanır)")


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
            QListWidget::item:hover {background: #345ade; color: white}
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
        self.status = QLabel()
        titles.addWidget(self.status)
        header.addLayout(titles, 1)
        layout.addLayout(header)
        self.active = QListWidget()
        self.active.setMaximumHeight(86)
        self.active_title = QLabel(EMPTY)
        self.active_title.setObjectName("section")
        layout.addWidget(self.active_title)
        layout.addWidget(self.active)
        label = QLabel(ROUTE)
        label.setObjectName("section")
        layout.addWidget(label)
        self.search = QLineEdit()
        self.search.setPlaceholderText(t("Find a program…", "Program ara…"))
        self.search.setClearButtonEnabled(True)
        self.search.textChanged.connect(self.filter)
        layout.addWidget(self.search)
        self.available = QListWidget()
        layout.addWidget(self.available, 1)
        for view in (self.available, self.active):
            view.itemClicked.connect(self.choose)
            view.itemActivated.connect(self.choose)
        self.actions = [(WARP, self.warp), (PAIR, self.pair), (OFF, self.off),
                        (REPORT, self.report), (QUIT, self.quit_direct)]
        for group in (self.actions[:2], self.actions[2:4], self.actions[4:]):
            row = QHBoxLayout()
            for text, action in group:
                button = QPushButton(text)
                button.clicked.connect(action)
                row.addWidget(button)
            layout.addLayout(row)
        self.timer = QTimer(self)
        self.timer.timeout.connect(self.refresh)
        self.poll = QProcess(self)
        self.poll.finished.connect(self.receive)
        self.poll.errorOccurred.connect(lambda _: self.status.setText(self.poll.errorString()))
        self.task = QProcess(self)
        self.task.finished.connect(self.done)
        self.task.errorOccurred.connect(self.start_error)
        self.tray.show()
        self.timer.start(6000)
        self.refresh()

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
        if self.tray.isSystemTrayAvailable():
            self.hide()
            event.ignore()
        elif self.busy:
            event.ignore()
        else:
            QApplication.quit()

    def refresh(self):
        if not self.busy and self.poll.state() == QProcess.ProcessState.NotRunning:
            self.poll.start(CLI, ["desktop-state"])

    def receive(self, code, _):
        data = bytes(self.poll.readAllStandardOutput())
        if self.busy:
            return
        try:
            self.render(json.loads(data))
        except (ValueError, KeyError):
            self.status.setText(t("Cannot read status", "Durum okunamadı"))

    def render(self, state):
        provider = "Cloudflare WARP" if state["warp"] else t("My server", "Sunucum")
        status = {
            "unknown": t("Helper unavailable", "Yardımcıya ulaşılamıyor"),
            "broken": t("Routing interrupted", "Yönlendirme kesildi"),
            "unpaired": t("Not set up", "Kurulmadı"),
            "down": t("Ready", "Hazır") + " · " + provider,
            "waiting": t("Waiting for handshake", "Bağlantı bekleniyor") + " · " + provider,
            "connected": t("Connected", "Bağlı") + " · " + provider,
            "stale": t("No answer", "Yanıt yok") + " · " + provider,
        }[state["health"]]
        self.status.setText(status)
        self.tray.setToolTip("Sideroute · " + status)
        if state == self.state or self.menu.isVisible():
            return
        self.state = state
        self.menu.clear()
        self.menu.addAction(t("Open Sideroute", "Sideroute’u aç"), self.present)
        self.menu.addAction(status, self.present)
        self.menu.addSeparator()
        for active, view in [(True, self.active), (False, self.available)]:
            apps = state["active" if active else "available"]
            if active:
                self.active_title.setText(REMOVE if apps else EMPTY)
                view.setVisible(bool(apps))
                self.menu.addAction(self.active_title.text()).setEnabled(False)
                menu = self.menu
            else:
                menu = self.menu.addMenu(ROUTE)
                menu.addAction(t("Search…", "Ara…"), self.present)
            view.clear()
            for name, pid in apps:
                text = f"{name}  ·  {pid}"
                item = QListWidgetItem(text, view)
                item.setData(Qt.ItemDataRole.UserRole, pid)
                menu.addAction(text.replace("&", "&&"), lambda checked=False, p=pid: self.toggle(p))
        self.filter()
        self.menu.addSeparator()
        for text, action in self.actions:
            self.menu.addAction(text, action)

    def filter(self):
        for i in range(self.available.count()):
            item = self.available.item(i)
            item.setHidden(self.search.text().casefold() not in item.text().casefold())

    def choose(self, item):
        self.toggle(item.data(Qt.ItemDataRole.UserRole))

    def toggle(self, pid):
        self.run(["toggle", str(pid)])

    def off(self):
        self.run(["off"])

    def quit_direct(self):
        self.run(["off"], after=self.stop)

    def report(self):
        self.run(["report"], after=self.show_report)

    def show_report(self):
        dialog = QDialog(self)
        dialog.setWindowTitle(REPORT)
        dialog.resize(550, 400)
        view = QPlainTextEdit()
        view.setReadOnly(True)
        view.setPlainText(bytes(self.task.readAllStandardOutput()).decode(errors="replace"))
        layout = QVBoxLayout(dialog)
        layout.addWidget(view)
        copy = QPushButton(t("Copy report", "Raporu kopyala"))
        copy.clicked.connect(lambda: QApplication.clipboard().setText(view.toPlainText()))
        layout.addWidget(copy)
        dialog.exec()

    def pair(self):
        code, ok = QInputDialog.getText(self, PAIR, t("Paste pairing code", "Eşleştirme kodunu yapıştır"),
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
        err = bytes(self.task.readAllStandardError()).decode(errors="replace").strip()
        self.refresh()
        if code or err:
            box = QMessageBox(self)
            box.setWindowTitle(t("Sideroute warning", "Sideroute uyarısı"))
            box.setTextFormat(Qt.TextFormat.PlainText)
            box.setText(err or t("Action cancelled or unavailable", "İşlem iptal edildi veya kullanılamıyor"))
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
    window = Desktop()
    bus.registerObject("/", window, QDBusConnection.RegisterOption.ExportAllSlots)
    if "--login" not in sys.argv:
        window.present()
    elif not window.tray.isSystemTrayAvailable():
        # The launcher can start a fresh window on desktops without a watcher.
        QTimer.singleShot(15000, lambda: None if window.isVisible() or window.tray.isSystemTrayAvailable() else app.quit())
    sys.exit(app.exec())


if __name__ == "__main__":
    main()
