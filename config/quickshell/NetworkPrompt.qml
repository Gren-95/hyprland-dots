// The Wi-Fi password prompt for NetworkManager's requests that are not
// answered in the network flyout (the flyout is closed, or the network is
// not the one being joined there): a top drawer like PolkitPrompt. Enter
// answers, Esc or Cancel gives up. The password lives only in the field and
// is cleared as soon as it is sent.
import QtQuick
import QtQuick.Layouts
import Quickshell

Scope {
    id: root

    readonly property var request: netService.prompts.length > 0 ? netService.prompts[0] : null
    // Something is typed in the field (never what).
    property bool typed: false

    Connections {
        target: netService
        function onSecretGone(id, name) {
            if (root.request && root.request.id === id && root.typed)
                netService.toast(netService.goneText(name), "");
        }
    }

    function submit(field) {
        if (!request || field.text.length === 0) return;
        netService.answer(request, field.text);
        field.text = "";
    }
    function cancel() {
        if (request) netService.answer(request, null);
    }

    PopupCard {
        open: root.request !== null
        cardWidth: 500
        cardHeight: 220
        exclusiveKeyboard: true
        onClosed: root.cancel()
        contentComponent: Component {
            Item {
                ColumnLayout {
                    anchors {
                        left: parent.left
                        right: parent.right
                        verticalCenter: parent.verticalCenter
                        margins: 20
                    }
                    spacing: Theme.spacing.lg

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: Theme.spacing.lg
                        Text {
                            text: "󰤪"
                            color: Theme.accent.blueBright
                            font.family: Theme.font
                            font.pixelSize: Theme.fontSize.hero
                        }
                        Text {
                            Layout.fillWidth: true
                            text: root.request ? "Wi-Fi network '" + root.request.name + "' needs a password" : ""
                            textFormat: Text.PlainText   // external text: never render markup
                            color: Theme.fg
                            font.family: Theme.font
                            font.pixelSize: Theme.fontSize.md
                            font.bold: true
                            wrapMode: Text.Wrap
                        }
                    }

                    Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: Theme.spacing.md
                        Rectangle {
                            Layout.fillWidth: true
                            Layout.preferredHeight: 42
                            radius: 8 * Theme.radiusScale
                            color: Theme.fgOnAccent
                            border.color: root.request && root.request.retry ? Theme.accent.redSoft
                                : field.activeFocus ? Theme.accent.blue : Theme.border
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
                                focus: true
                                onAccepted: root.submit(field)
                                onTextChanged: root.typed = text.length > 0
                                Component.onDestruction: root.typed = false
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
                            // A queued request for another network starts empty.
                            Connections {
                                target: root
                                function onRequestChanged() {
                                    field.text = "";
                                    reveal.on = false;
                                }
                            }
                            Timer {
                                id: focusDelay
                                interval: 80
                                onTriggered: field.forceActiveFocus()
                            }
                            Component.onCompleted: focusDelay.restart()
                        }
                        // Show-password toggle.
                        Rectangle {
                            id: reveal
                            property bool on: false
                            implicitWidth: 42
                            implicitHeight: 42
                            radius: 8 * Theme.radiusScale
                            color: revealMa.containsMouse ? Theme.bgActive : "transparent"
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
                                onClicked: { reveal.on = !reveal.on; field.forceActiveFocus(); }
                            }
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: Theme.spacing.md

                        Text {
                            Layout.fillWidth: true
                            visible: !!root.request && root.request.retry
                            text: "Wrong password"
                            color: Theme.accent.redSoft
                            font.family: Theme.font
                            font.pixelSize: Theme.fontSize.sm
                        }
                        Item { Layout.fillWidth: true; visible: !root.request || !root.request.retry }

                        Rectangle {
                            Layout.preferredWidth: 90
                            Layout.preferredHeight: 32
                            radius: 8 * Theme.radiusScale
                            color: cancelMouse.containsMouse ? Theme.border : "transparent"
                            border.color: Theme.border
                            border.width: 1
                            Text {
                                anchors.centerIn: parent
                                text: "Cancel"
                                color: Theme.fgMuted
                                font.family: Theme.font
                                font.pixelSize: Theme.fontSize.base
                            }
                            MouseArea {
                                id: cancelMouse
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: root.cancel()
                            }
                        }

                        Rectangle {
                            readonly property bool enabledNow: field.text.length > 0
                            Layout.preferredWidth: 110
                            Layout.preferredHeight: 32
                            radius: 8 * Theme.radiusScale
                            color: !enabledNow ? Theme.bgInset : (okMouse.containsMouse ? Theme.accent.blueDeep : Theme.accent.blue)
                            Text {
                                anchors.centerIn: parent
                                text: "Connect"
                                color: parent.enabledNow ? Theme.fgOnAccent : Theme.disabled
                                font.family: Theme.font
                                font.pixelSize: Theme.fontSize.base
                                font.bold: true
                            }
                            MouseArea {
                                id: okMouse
                                anchors.fill: parent
                                hoverEnabled: true
                                enabled: parent.enabledNow
                                cursorShape: Qt.PointingHandCursor
                                onClicked: root.submit(field)
                            }
                        }
                    }
                }
            }
        }
    }
}
