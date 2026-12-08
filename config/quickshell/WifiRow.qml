// One Wi-Fi network in the network flyout: strength glyph, name with a state
// line, a lock for secured networks. The connected row opens its details
// (IP address, Disconnect, Forget); a secured network with no saved
// password opens an inline password field (Enter connects, Esc cancels),
// also used when NetworkManager asks again for the network being joined.
// The field is cleared as soon as its text is handed on.
import QtQuick
import QtQuick.Layouts

Rectangle {
    id: wr
    property var network
    property bool highlighted: false
    property bool connecting: false
    // The password field is open.
    property bool editing: false
    property bool wrongPassword: false
    property bool detailsOpen: false
    property string ip: ""
    // Something is typed in the password field.
    readonly property bool hasText: field.text.length > 0
    signal hovered()
    signal clicked()
    signal passwordEntered(string password)
    signal cancelled()
    signal disconnectClicked()
    signal forgetClicked()

    readonly property bool isActive: !!network && network.active
    readonly property bool isSaved: !!network && network.saved !== null
    readonly property int strength: network ? network.signal : 0
    readonly property string strengthGlyph: strength >= 75 ? "󰤨" : strength >= 50 ? "󰤥" : strength >= 25 ? "󰤢" : "󰤟"
    readonly property string stateText: connecting ? "Connecting…"
        : isActive ? "Connected"
        : isSaved ? "Saved"
        : ""
    readonly property color stateColor: connecting ? Theme.accent.yellow
        : isActive ? Theme.accent.green
        : Theme.muted

    function focusField() { field.forceActiveFocus(); }
    function _submit() {
        if (field.text.length === 0) return;
        wr.passwordEntered(field.text);
        field.text = "";
    }

    onEditingChanged: {
        field.text = "";
        reveal.on = false;
        if (editing) Qt.callLater(focusField);
    }
    onWrongPasswordChanged: if (wrongPassword && editing) Qt.callLater(focusField)

    Layout.fillWidth: true
    implicitHeight: col.implicitHeight
    radius: 10 * Theme.radiusScale
    clip: true
    color: highlighted ? Theme.bgActive : (rowMa.containsMouse ? Theme.bgHover : "transparent")
    Behavior on color { ColorAnimation { duration: Theme.duration.fast } }

    ColumnLayout {
        id: col
        anchors.left: parent.left
        anchors.right: parent.right
        spacing: 0

        // ----- Main row -----
        Item {
            Layout.fillWidth: true
            implicitHeight: 52
            scale: rowMa.pressed ? 0.985 : 1.0
            Behavior on scale { NumberAnimation { duration: Theme.duration.fast; easing.type: Theme.easing.standard } }

            // Selection / connected accent rail.
            Rectangle {
                anchors.left: parent.left
                anchors.verticalCenter: parent.verticalCenter
                width: 3
                height: parent.height - 18
                radius: 1.5 * Theme.radiusScale
                color: Theme.accent.blueBright
                opacity: wr.isActive ? 1.0 : (wr.highlighted ? 0.8 : 0.0)
                Behavior on opacity { NumberAnimation { duration: Theme.duration.fast } }
            }

            MouseArea {
                id: rowMa
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: wr.clicked()
                onContainsMouseChanged: if (containsMouse) wr.hovered()
            }

            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: Theme.spacing.lg
                anchors.rightMargin: Theme.spacing.md
                spacing: Theme.spacing.lg

                Rectangle {
                    Layout.preferredWidth: 36
                    Layout.preferredHeight: 36
                    radius: width / 2
                    color: wr.isActive ? Theme.alpha(Theme.accent.blue, 0.2) : Theme.bgInset
                    border.color: wr.isActive ? Theme.accent.blue : Theme.borderStrong
                    border.width: 1
                    Behavior on color { ColorAnimation { duration: Theme.duration.normal } }
                    Text {
                        anchors.centerIn: parent
                        text: wr.strengthGlyph
                        color: wr.isActive ? Theme.accent.blueBright : (wr.isSaved ? Theme.fgMuted : Theme.mutedDeep)
                        font.family: Theme.font
                        font.pixelSize: Theme.fontSize.lg
                    }
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 1
                    Text {
                        Layout.fillWidth: true
                        text: wr.network ? wr.network.ssid : ""
                        textFormat: Text.PlainText   // external text: never render markup
                        color: wr.isActive ? Theme.fg : Theme.fgMuted
                        elide: Text.ElideRight
                        font.family: Theme.font
                        font.pixelSize: Theme.fontSize.md
                        font.bold: wr.isActive
                    }
                    Text {
                        visible: wr.stateText !== ""
                        text: wr.stateText
                        color: wr.stateColor
                        font.family: Theme.font
                        font.pixelSize: Theme.fontSize.sm
                    }
                }

                Spinner {
                    visible: wr.connecting
                    color: Theme.accent.yellow
                    implicitWidth: 16
                    implicitHeight: 16
                }
                Text {
                    visible: !!wr.network && wr.network.secured
                    text: "󰌾"
                    color: Theme.mutedDeep
                    font.family: Theme.font
                    font.pixelSize: Theme.fontSize.md
                }
                // Details toggle of the connected row.
                Text {
                    visible: wr.isActive
                    text: "󰅀"
                    rotation: wr.detailsOpen ? 180 : 0
                    color: Theme.muted
                    font.family: Theme.font
                    font.pixelSize: Theme.fontSize.lg
                    Behavior on rotation { NumberAnimation { duration: Theme.duration.normal; easing.type: Theme.easing.standard } }
                }
            }
        }

        // ----- Password field -----
        ColumnLayout {
            Layout.fillWidth: true
            Layout.leftMargin: Theme.spacing.lg
            Layout.rightMargin: Theme.spacing.lg
            Layout.bottomMargin: Theme.spacing.md
            visible: wr.editing
            spacing: Theme.spacing.sm

            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spacing.md
                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 38
                    radius: 8 * Theme.radiusScale
                    color: Theme.bgInset
                    border.color: wr.wrongPassword ? Theme.accent.redSoft
                        : field.activeFocus ? Theme.accentPrimary : Theme.border
                    border.width: 1
                    TextInput {
                        id: field
                        anchors.fill: parent
                        anchors.leftMargin: 12
                        anchors.rightMargin: 12
                        verticalAlignment: TextInput.AlignVCenter
                        clip: true
                        color: Theme.fg
                        font.family: Theme.font
                        font.pixelSize: Theme.fontSize.md
                        echoMode: reveal.on ? TextInput.Normal : TextInput.Password
                        passwordCharacter: "•"
                        selectByMouse: true
                        onAccepted: wr._submit()
                        Keys.onEscapePressed: (e) => { wr.cancelled(); e.accepted = true; }
                    }
                    Text {
                        anchors.fill: parent
                        anchors.leftMargin: 12
                        verticalAlignment: Text.AlignVCenter
                        visible: field.text.length === 0
                        text: "Password"
                        color: Theme.disabled
                        font.family: Theme.font
                        font.pixelSize: Theme.fontSize.md
                    }
                }
                // Show-password toggle.
                Rectangle {
                    id: reveal
                    property bool on: false
                    implicitWidth: 38
                    implicitHeight: 38
                    radius: 8 * Theme.radiusScale
                    color: revealMa.containsMouse ? Theme.bgActive : Theme.bgInset
                    border.color: Theme.border
                    border.width: 1
                    Text {
                        anchors.centerIn: parent
                        text: reveal.on ? "󰈉" : "󰈈"
                        color: reveal.on ? Theme.accentPrimary : Theme.muted
                        font.family: Theme.font
                        font.pixelSize: Theme.fontSize.lg
                    }
                    MouseArea {
                        id: revealMa
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: { reveal.on = !reveal.on; wr.focusField(); }
                    }
                }
                Rectangle {
                    readonly property bool enabledNow: field.text.length > 0
                    implicitWidth: joinText.implicitWidth + 28
                    implicitHeight: 38
                    radius: 8 * Theme.radiusScale
                    color: !enabledNow ? Theme.bgInset : (joinMa.containsMouse ? Theme.accent.blueDeep : Theme.alpha(Theme.accent.blue, 0.25))
                    border.color: enabledNow ? Theme.accent.blue : Theme.border
                    border.width: 1
                    Text {
                        id: joinText
                        anchors.centerIn: parent
                        text: "Connect"
                        color: parent.enabledNow ? Theme.fg : Theme.disabled
                        font.family: Theme.font
                        font.pixelSize: Theme.fontSize.base
                    }
                    MouseArea {
                        id: joinMa
                        anchors.fill: parent
                        hoverEnabled: true
                        enabled: parent.enabledNow
                        cursorShape: Qt.PointingHandCursor
                        onClicked: wr._submit()
                    }
                }
            }
            Text {
                visible: wr.wrongPassword
                text: "Wrong password"
                color: Theme.accent.redSoft
                font.family: Theme.font
                font.pixelSize: Theme.fontSize.sm
            }
        }

        // ----- Details of the connected network -----
        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: Theme.spacing.lg
            Layout.rightMargin: Theme.spacing.md
            Layout.bottomMargin: Theme.spacing.md
            visible: wr.isActive && wr.detailsOpen
            spacing: Theme.spacing.md
            Text {
                Layout.fillWidth: true
                text: wr.ip !== "" ? "IP " + wr.ip : ""
                color: Theme.muted
                elide: Text.ElideRight
                font.family: Theme.font
                font.pixelSize: Theme.fontSize.sm
            }
            Repeater {
                model: [
                    { label: "Disconnect", danger: false },
                    { label: "Forget", danger: true },
                ]
                delegate: Rectangle {
                    id: btn
                    required property var modelData
                    implicitWidth: btnText.implicitWidth + 24
                    implicitHeight: 30
                    radius: 8 * Theme.radiusScale
                    color: btnMa.containsMouse ? Theme.bgActive : Theme.bgInset
                    border.color: btnMa.containsMouse && btn.modelData.danger ? Theme.accent.redSoft : Theme.border
                    border.width: 1
                    Text {
                        id: btnText
                        anchors.centerIn: parent
                        text: btn.modelData.label
                        color: btn.modelData.danger ? Theme.accent.redSoft : Theme.fgMuted
                        font.family: Theme.font
                        font.pixelSize: Theme.fontSize.sm
                    }
                    MouseArea {
                        id: btnMa
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: btn.modelData.danger ? wr.forgetClicked() : wr.disconnectClicked()
                    }
                }
            }
        }
    }
}
