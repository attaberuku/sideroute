// sideroute: sends the window's PID to the sideroute D-Bus service, which moves the whole app
// into the tunnel (or back) without restarting it. KWin's callDBus sends numbers as int32.
function toggle(window) {
    if (!window || !window.pid) return;
    callDBus("io.github.attaberuku.Sideroute", "/io/github/attaberuku/Sideroute",
             "io.github.attaberuku.Sideroute", "Toggle", window.pid);
}

const turkish = readConfig("Language", "").split("_")[0] === "tr";
registerUserActionsMenu(function (window) {
    return {
        text: turkish ? "Programı tünele al / tünelden çıkar" : "Route through Sideroute (on / off)",
        icon: "network-vpn",
        triggered: function () { toggle(window); }
    };
});

registerShortcut("SiderouteToggle",
                 turkish ? "Sideroute: Etkin penceredeki programı tünele al / tünelden çıkar" :
                 "Sideroute: move the active window's app into the tunnel / back",
                 "Meta+Alt+V", function () { toggle(workspace.activeWindow); });
