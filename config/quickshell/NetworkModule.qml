import QtQuick
import QtQuick.Layouts
import QtQuick.Controls
import Quickshell

// Network bar icon and flyout: Wi-Fi (radio switch, networks, inline
// password), VPNs and Tailscale, wired state. Everything goes through
// netService (NetworkService.qml), which runs dots-net.
Item {
    id: net
    property var parentBar
    property bool popupOpen: false
    property bool pinned: false
    // Default flyout anchor (placement-aware, bound from shell.qml) and a
    // per-open override set by toggleOpen(from). Fallback: own icon.
    property Item flyoutAnchor: null
    property Item _openAnchor: null
    signal navigateNext()
    signal navigatePrev()

    readonly property var st: netService.state
    readonly property bool wifiAvailable: !!st && st.wifi.available
    readonly property bool wifiOn: wifiAvailable && st.wifi.enabled
    readonly property bool scanning: wifiOn && st.wifi.scanning
    readonly property var networks: wifiOn ? st.networks : []
    readonly property var vpns: st ? st.vpns : []
    readonly property var tailscale: st ? st.tailscale : null
    readonly property var activeNetwork: networks.find(n => n.active) ?? null
    readonly property bool wiredUp: !!st && st.wired.connected
    readonly property bool vpnUp: (!!tailscale && tailscale.running) || vpns.some(v => v.active)

    // The bar glyph: Wi-Fi strength, wired, Wi-Fi with nothing joined, off.
    readonly property string glyph: {
        if (activeNetwork) {
            const s = activeNetwork.signal;
            return s >= 75 ? "󰤨" : s >= 50 ? "󰤥" : s >= 25 ? "󰤢" : "󰤟";
        }
        if (wiredUp) return "󰈀";
        if (wifiOn) return "󰤯";
        return "󰤮";
    }
    readonly property color glyphColor: st && st.connecting ? Theme.accent.yellow
        : (activeNetwork || wiredUp) ? Theme.fgMuted : Theme.mutedDeep

    // Keyboard stops, by key so a new snapshot that reorders the list keeps
    // the selection on the same item: the Wi-Fi switch, the networks,
    // Tailscale, the VPNs, the speed test buttons, then "Network settings".
    readonly property var stops: {
        const s = [];
        if (wifiAvailable) s.push("wifi");
        for (const n of networks) s.push("net:" + n.ssid);
        if (tailscale && tailscale.installed) s.push("tailscale");
        for (const v of vpns) s.push("vpn:" + v.uuid);
        if (speedRow.installed) s.push("speedtest");
        s.push("speedtest-web");
        s.push("settings");
        return s;
    }
    property string selected: ""
    readonly property int tabIndex: Math.max(0, stops.indexOf(selected))
    readonly property string current: stops[tabIndex] ?? ""

    // The network whose password field is open, and the one showing details.
    property string editingSsid: ""
    property string detailsSsid: ""
    // A network that left the list (out of range) takes its password field
    // along, and so does the request that waits on it: no row is left to
    // show it, so it is given up now instead of after its 110 s deadline.
    onNetworksChanged: {
        const left = ssid => ssid !== "" && !networks.some(n => n.ssid === ssid);
        if (left(editingSsid)) editingSsid = "";
        const request = netService.inlineRequest;
        if (request && left(request.name)) netService.answer(request, null);
        if (left(netService.joining)) netService.joining = "";
    }
    property string wifiIp: ""

    // Popup height follows the content (up to what the screen allows), and
    // keeps the height it had when it opened: a longer list scrolls.
    readonly property real fitHeight: Math.min(
        parentBar && parentBar.screen ? parentBar.screen.height - 160 : 700,
        contentCol.implicitHeight + Theme.spacing.xl * 2)
    property real lockedHeight: 0
    Timer {
        id: lockTimer
        interval: 60
        onTriggered: net.lockedHeight = net.fitHeight
    }

    function toggleOpen(from) {
        _openAnchor = from ?? null;
        popupOpen = !popupOpen;
    }
    function openAt(idx) {
        _openAnchor = null;   // ring hops open at the module's own anchor
        popupOpen = true;
        const n = stops.length;
        selected = stops[idx < 0 ? n - 1 : Math.min(idx, n - 1)];
    }
    function cycle(delta) {
        const n = stops.length;
        selected = stops[(tabIndex + delta + n) % n];
    }

    onPopupOpenChanged: {
        lockedHeight = 0;
        editingSsid = "";
        detailsSsid = "";
        netService.joining = "";
        if (popupOpen) {
            selected = stops[0];
            scan();
            lockTimer.restart();
        }
    }

    function scan() { if (wifiOn) netService.send({ cmd: "scan" }); }
    Timer {
        interval: 10000
        repeat: true
        running: net.popupOpen && net.wifiOn
        onTriggered: net.scan()
    }

    function requestFor(ssid) {
        const r = netService.inlineRequest;
        return r && r.name === ssid ? r : null;
    }
    function join(ssid) {
        netService.joining = ssid;
        editingSsid = "";
    }
    // Click or Enter on a network.
    function pickNetwork(n) {
        if (!n) return;
        if (n.active) {
            detailsSsid = detailsSsid === n.ssid ? "" : n.ssid;
            if (detailsSsid !== "") readIp();
        } else if (requestFor(n.ssid) || editingSsid === n.ssid) {
            cancelPassword(n.ssid);
        } else if (n.saved !== null) {
            join(n.ssid);
            netService.send({ cmd: "activate", uuid: n.saved });
        } else if (!n.secured) {
            join(n.ssid);
            netService.send({ cmd: "connect", ssid: n.ssid, password: null });
        } else {
            netService.joining = n.ssid;
            editingSsid = n.ssid;
        }
    }
    function submitPassword(ssid, password) {
        const request = requestFor(ssid);
        if (request) netService.answer(request, password);
        else netService.send({ cmd: "connect", ssid: ssid, password: password });
        editingSsid = "";
        contentCol.forceActiveFocus();
    }
    function cancelPassword(ssid) {
        const request = requestFor(ssid);
        if (request) netService.answer(request, null);
        editingSsid = "";
        contentCol.forceActiveFocus();
    }
    // The Wi-Fi interface's IPv4 address, for the connected row's details.
    function readIp() {
        wifiIp = "";
        Cmd.run(["ip", "-j", "-4", "addr", "show"], (ok, out) => {
            if (!ok) return;
            const wifi = JSON.parse(out).find(i => /^wl/.test(i.ifname) && i.addr_info.length > 0);
            net.wifiIp = wifi ? wifi.addr_info[0].local : "";
        });
    }
    function setVpn(v, on) { netService.send({ cmd: "vpn", uuid: v.uuid, on: on }); }
    function setTailscale(on) { netService.send({ cmd: "tailscale", on: on }); }
    function setWifi(on) { netService.send({ cmd: "wifi", on: on }); }
    function openSettings() {
        Cmd.run([Paths.home + "/.local/bin/settings", "-p", "network"]);
        popupOpen = false;
    }
    function activateCurrent() {
        const key = current;
        if (key === "wifi") setWifi(!wifiOn);
        else if (key === "settings") openSettings();
        else if (key === "speedtest") speedRow.run();
        else if (key === "speedtest-web") speedRow.openWeb();
        else if (key === "tailscale") setTailscale(!tailscale.running);
        else if (key.startsWith("net:")) pickNetwork(networks.find(n => "net:" + n.ssid === key));
        else if (key.startsWith("vpn:")) {
            const v = vpns.find(v => "vpn:" + v.uuid === key);
            if (v) setVpn(v, !v.active);
        }
    }

    // A pill switch: on/off, highlighted when it is the keyboard stop.
    component NetSwitch: Rectangle {
        id: sw
        property bool on: false
        property bool highlighted: false
        signal toggled()
        implicitWidth: 40
        implicitHeight: 22
        radius: height / 2
        color: on ? Theme.accent.blueDeep : Theme.bgInset
        border.color: highlighted ? Theme.fg : (on ? Theme.accent.blue : Theme.borderStrong)
        border.width: highlighted ? 2 : 1
        Behavior on color { ColorAnimation { duration: Theme.duration.normal } }
        Rectangle {
            width: 16
            height: 16
            radius: 8
            anchors.verticalCenter: parent.verticalCenter
            x: sw.on ? parent.width - width - 3 : 3
            color: sw.on ? Theme.fg : Theme.mutedDeep
            Behavior on x { NumberAnimation { duration: Theme.duration.normal; easing.type: Theme.easing.standard } }
        }
        MouseArea {
            anchors.fill: parent
            cursorShape: Qt.PointingHandCursor
            onClicked: sw.toggled()
        }
    }

    // One VPN (or Tailscale) with its switch.
    component VpnRow: Rectangle {
        id: vr
        property string name: ""
        property string detail: ""
        property bool on: false
        property bool highlighted: false
        signal toggled()
        signal hovered()
        Layout.fillWidth: true
        implicitHeight: 44
        radius: 10 * Theme.radiusScale
        color: highlighted ? Theme.bgActive : (vrMa.containsMouse ? Theme.bgHover : "transparent")
        Behavior on color { ColorAnimation { duration: Theme.duration.fast } }
        MouseArea {
            id: vrMa
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: vr.toggled()
            onContainsMouseChanged: if (containsMouse) vr.hovered()
        }
        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: Theme.spacing.lg
            anchors.rightMargin: Theme.spacing.md
            spacing: Theme.spacing.lg
            Text {
                text: "󰒃"
                color: vr.on ? Theme.accent.purple : Theme.mutedDeep
                font.family: Theme.font
                font.pixelSize: Theme.fontSize.lg
            }
            Text {
                Layout.fillWidth: true
                text: vr.name
                textFormat: Text.PlainText
                color: vr.on ? Theme.fg : Theme.fgMuted
                elide: Text.ElideRight
                font.family: Theme.font
                font.pixelSize: Theme.fontSize.md
            }
            Text {
                visible: vr.detail !== ""
                Layout.maximumWidth: 160
                text: vr.detail
                textFormat: Text.PlainText
                color: Theme.muted
                elide: Text.ElideRight
                font.family: Theme.font
                font.pixelSize: Theme.fontSize.sm
            }
            NetSwitch {
                on: vr.on
                highlighted: vr.highlighted
                onToggled: vr.toggled()
            }
        }
    }

    Layout.fillHeight: true
    implicitWidth: iconBox.implicitWidth + 20

    BarHover { hovered: netHover.hovered; active: net.popupOpen && (net._openAnchor ?? net.flyoutAnchor ?? net) === net }

    Item {
        id: iconBox
        anchors.centerIn: parent
        implicitWidth: iconText.implicitWidth
        implicitHeight: iconText.implicitHeight
        Text {
            id: iconText
            text: net.glyph
            color: net.glyphColor
            font.family: Theme.font
            font.pixelSize: Theme.fontSize.md
            Behavior on color { ColorAnimation { duration: Theme.duration.fast } }
        }
        // A VPN or Tailscale is up.
        Rectangle {
            visible: net.vpnUp
            width: 6
            height: 6
            radius: 3
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.rightMargin: -3
            anchors.topMargin: 1
            color: Theme.accent.purple
        }
    }

    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        acceptedButtons: Qt.LeftButton
        onClicked: net.toggleOpen()
    }

    HoverHandler { id: netHover }
    BarTooltip {
        bar: net.parentBar
        target: net
        text: "Network · " + (net.activeNetwork ? net.activeNetwork.ssid : net.wiredUp ? "Wired" : "Not connected")
              + (net.vpnUp ? " · VPN" : "")
        active: netHover.hovered && !net.popupOpen
    }

    BarFlyout {
        id: popup
        parentBar: net.parentBar
        open: net.popupOpen
        cardWidth: settingsStore.flyoutSize("wifi", "w", 460)
        cardHeight: settingsStore.flyoutSize("wifi", "h", net.lockedHeight > 0 ? net.lockedHeight : net.fitHeight)
        pinned: net.pinned
        onDismissed: net.popupOpen = false
        onKeyPressed: (e) => {
            const ctrl = (e.modifiers & Qt.ControlModifier) !== 0;
            // Left and Right a password field did not take (at its ends) stay there.
            const typing = net.editingSsid !== "" || !!netService.inlineRequest;
            if (ctrl && (e.key === Qt.Key_Right || e.key === Qt.Key_L)) {
                net.navigateNext();
            } else if (ctrl && (e.key === Qt.Key_Left || e.key === Qt.Key_H)) {
                net.navigatePrev();
            } else if (e.key === Qt.Key_Down || e.key === Qt.Key_J || (!typing && (e.key === Qt.Key_Right || e.key === Qt.Key_L))) {
                net.cycle(1);
            } else if (e.key === Qt.Key_Up || e.key === Qt.Key_K || (!typing && (e.key === Qt.Key_Left || e.key === Qt.Key_H))) {
                net.cycle(-1);
            } else if (typing && (e.key === Qt.Key_Left || e.key === Qt.Key_Right)) {
                // stays in the field
            } else if (e.key === Qt.Key_Return || e.key === Qt.Key_Enter || e.key === Qt.Key_Space) {
                net.activateCurrent();
            } else if (e.key === Qt.Key_D) {
                net.openSettings();
            } else {
                return;
            }
            e.accepted = true;
        }

        ColumnLayout {
            id: contentCol
            anchors.fill: parent
            anchors.margins: Theme.spacing.xl
            spacing: Theme.spacing.lg

            // ===== Header =====
            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spacing.md
                PinButton {
                    pinned: net.pinned
                    onToggled: net.pinned = !net.pinned
                }
                Text {
                    Layout.fillWidth: true
                    text: "Network"
                    color: Theme.fg
                    font.family: Theme.font
                    font.pixelSize: Theme.fontSize.lg
                    font.bold: true
                    horizontalAlignment: Text.AlignHCenter
                }
                // Balances the pin button so the title stays centered.
                Item { implicitWidth: 22; implicitHeight: 22 }
            }

            Flickable {
                id: flick
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.preferredHeight: listCol.implicitHeight
                clip: true
                contentWidth: width
                contentHeight: listCol.implicitHeight
                boundsBehavior: Flickable.StopAtBounds
                ScrollBar.vertical: ThinScrollBar {
                    policy: flick.contentHeight > flick.height + 2 ? ScrollBar.AsNeeded : ScrollBar.AlwaysOff
                }

                ColumnLayout {
                    id: listCol
                    width: flick.width - Theme.spacing.md
                    spacing: Theme.spacing.lg

                    Text {
                        Layout.fillWidth: true
                        Layout.topMargin: Theme.spacing.xl
                        Layout.bottomMargin: Theme.spacing.xl
                        visible: !net.st
                        text: "The network service is not running."
                        color: Theme.mutedDeep
                        font.family: Theme.font
                        font.pixelSize: Theme.fontSize.base
                        horizontalAlignment: Text.AlignHCenter
                    }

                    // ===== Wi-Fi =====
                    Rectangle {
                        Layout.fillWidth: true
                        visible: net.wifiAvailable
                        implicitHeight: wifiCol.implicitHeight + Theme.spacing.xl * 2
                        radius: 10 * Theme.radiusScale
                        color: Theme.bg
                        border.color: Theme.border
                        border.width: 1
                        ColumnLayout {
                            id: wifiCol
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.top: parent.top
                            anchors.margins: Theme.spacing.xl
                            spacing: Theme.spacing.md
                            RowLayout {
                                Layout.fillWidth: true
                                spacing: Theme.spacing.md
                                Text {
                                    text: "Wi-Fi"
                                    color: Theme.mutedDeep
                                    font.family: Theme.font
                                    font.pixelSize: Theme.fontSize.sm
                                    font.letterSpacing: 1
                                    font.bold: true
                                    font.capitalization: Font.AllUppercase
                                }
                                Item { Layout.fillWidth: true }
                                NetSwitch {
                                    on: net.wifiOn
                                    highlighted: net.current === "wifi"
                                    onToggled: { net.selected = "wifi"; net.setWifi(!net.wifiOn); }
                                }
                            }
                            Text {
                                Layout.fillWidth: true
                                Layout.topMargin: Theme.spacing.md
                                Layout.bottomMargin: Theme.spacing.md
                                visible: !net.wifiOn || (net.networks.length === 0 && !net.scanning)
                                text: !net.wifiOn ? "Wi-Fi is off." : "No networks found."
                                color: Theme.mutedDeep
                                font.family: Theme.font
                                font.pixelSize: Theme.fontSize.base
                                horizontalAlignment: Text.AlignHCenter
                            }
                            ColumnLayout {
                                Layout.fillWidth: true
                                spacing: 2
                                Repeater {
                                    // Keyed by SSID: a new snapshot updates the rows in
                                    // place, so an open password field keeps its text and focus.
                                    model: ScriptModel { values: net.networks; objectProp: "ssid" }
                                    delegate: WifiRow {
                                        id: row
                                        required property var modelData
                                        network: modelData
                                        highlighted: net.current === "net:" + modelData.ssid
                                        connecting: net.st.connecting === modelData.ssid
                                        editing: net.editingSsid === modelData.ssid || !!net.requestFor(modelData.ssid)
                                        wrongPassword: !!net.requestFor(modelData.ssid) && net.requestFor(modelData.ssid).retry
                                        detailsOpen: net.detailsSsid === modelData.ssid
                                        ip: net.wifiIp
                                        onHovered: net.selected = "net:" + modelData.ssid
                                        onClicked: { net.selected = "net:" + modelData.ssid; net.pickNetwork(modelData); }
                                        onPasswordEntered: (password) => net.submitPassword(modelData.ssid, password)
                                        onCancelled: net.cancelPassword(modelData.ssid)
                                        onDisconnectClicked: { net.detailsSsid = ""; netService.send({ cmd: "disconnect", uuid: modelData.saved }); }
                                        onForgetClicked: { net.detailsSsid = ""; netService.send({ cmd: "forget", uuid: modelData.saved }); }
                                        // The request this row answers ended without an answer.
                                        Connections {
                                            target: netService
                                            function onSecretGone(id, name) {
                                                const request = net.requestFor(modelData.ssid);
                                                if (request && request.id === id && row.hasText)
                                                    netService.toast(netService.goneText(name), "");
                                            }
                                        }
                                    }
                                }
                            }
                            RowLayout {
                                visible: net.scanning
                                Layout.leftMargin: Theme.spacing.lg
                                spacing: Theme.spacing.sm
                                Text {
                                    text: "󰑐"
                                    color: Theme.mutedDeep
                                    font.family: Theme.font
                                    font.pixelSize: Theme.fontSize.base
                                    RotationAnimator on rotation {
                                        running: net.scanning && net.popupOpen
                                        from: 0; to: 360; duration: 1400
                                        loops: Animation.Infinite
                                    }
                                }
                                Text {
                                    text: "Scanning…"
                                    color: Theme.mutedDeep
                                    font.family: Theme.font
                                    font.pixelSize: Theme.fontSize.sm
                                }
                            }
                        }
                    }

                    // ===== VPN =====
                    Rectangle {
                        Layout.fillWidth: true
                        visible: (!!net.tailscale && net.tailscale.installed) || net.vpns.length > 0
                        implicitHeight: vpnCol.implicitHeight + Theme.spacing.xl * 2
                        radius: 10 * Theme.radiusScale
                        color: Theme.bg
                        border.color: Theme.border
                        border.width: 1
                        ColumnLayout {
                            id: vpnCol
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.top: parent.top
                            anchors.margins: Theme.spacing.xl
                            spacing: Theme.spacing.md
                            Text {
                                text: "VPN"
                                color: Theme.mutedDeep
                                font.family: Theme.font
                                font.pixelSize: Theme.fontSize.sm
                                font.letterSpacing: 1
                                font.bold: true
                            }
                            ColumnLayout {
                                Layout.fillWidth: true
                                spacing: 2
                                VpnRow {
                                    visible: !!net.tailscale && net.tailscale.installed
                                    name: "Tailscale"
                                    detail: net.tailscale && net.tailscale.running ? net.tailscale.tailnet : ""
                                    on: !!net.tailscale && net.tailscale.running
                                    highlighted: net.current === "tailscale"
                                    onHovered: net.selected = "tailscale"
                                    onToggled: { net.selected = "tailscale"; net.setTailscale(!on); }
                                }
                                Repeater {
                                    model: ScriptModel { values: net.vpns; objectProp: "uuid" }
                                    delegate: VpnRow {
                                        required property var modelData
                                        name: modelData.name
                                        on: modelData.active
                                        highlighted: net.current === "vpn:" + modelData.uuid
                                        onHovered: net.selected = "vpn:" + modelData.uuid
                                        onToggled: { net.selected = "vpn:" + modelData.uuid; net.setVpn(modelData, !modelData.active); }
                                    }
                                }
                            }
                        }
                    }

                    Text {
                        Layout.fillWidth: true
                        visible: !!net.st && !!net.st.error
                        text: net.st && net.st.error ? net.st.error : ""
                        textFormat: Text.PlainText
                        color: Theme.accent.redSoft
                        wrapMode: Text.WordWrap
                        font.family: Theme.font
                        font.pixelSize: Theme.fontSize.sm
                        horizontalAlignment: Text.AlignHCenter
                    }
                }
            }

            // ===== Footer: speed test result and wired state; buttons =====
            RowLayout {
                Layout.fillWidth: true
                visible: speedRow.statusText !== "" || wiredText.visible
                spacing: Theme.spacing.md
                Spinner {
                    visible: speedRow.running
                    color: Theme.accent.blueBright
                    implicitWidth: 14
                    implicitHeight: 14
                }
                Text {
                    Layout.fillWidth: true
                    text: speedRow.statusText
                    textFormat: Text.PlainText
                    color: speedRow.failed ? Theme.accent.redSoft : Theme.fgMuted
                    elide: Text.ElideRight
                    font.family: Theme.font
                    font.pixelSize: Theme.fontSize.sm
                }
                Text {
                    id: wiredText
                    visible: !!net.st && net.st.wired.available
                    text: "Wired: " + (net.wiredUp ? "connected" : "not connected")
                    color: net.wiredUp ? Theme.accent.green : Theme.muted
                    font.family: Theme.font
                    font.pixelSize: Theme.fontSize.sm
                }
            }
            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spacing.md
                SpeedTestRow {
                    id: speedRow
                    highlight: net.current === "speedtest" ? "run" : net.current === "speedtest-web" ? "web" : ""
                    onHovered: (key) => net.selected = key === "run" ? "speedtest" : "speedtest-web"
                }
                Item { Layout.fillWidth: true }
                Rectangle {
                    implicitWidth: settingsText.implicitWidth + 24
                    implicitHeight: 30
                    radius: 8 * Theme.radiusScale
                    color: settingsMa.containsMouse ? Theme.bgActive : Theme.bgInset
                    border.color: net.current === "settings" ? Theme.fg : Theme.border
                    border.width: net.current === "settings" ? 2 : 1
                    Text {
                        id: settingsText
                        anchors.centerIn: parent
                        text: "Network settings"
                        color: Theme.fgMuted
                        font.family: Theme.font
                        font.pixelSize: Theme.fontSize.sm
                    }
                    MouseArea {
                        id: settingsMa
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: net.openSettings()
                        onContainsMouseChanged: if (containsMouse) net.selected = "settings"
                    }
                }
            }

            Text {
                Layout.fillWidth: true
                text: "↑↓ move · ↵ select · D settings · esc close"
                color: Theme.mutedDeep
                font.family: Theme.font
                font.pixelSize: Theme.fontSize.xs
                horizontalAlignment: Text.AlignHCenter
                opacity: 0.65
            }
        }
    }
}
