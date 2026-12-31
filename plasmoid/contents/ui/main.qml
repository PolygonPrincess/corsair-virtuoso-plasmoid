import QtQuick
import QtQuick.Layouts

import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import org.kde.plasma.components as PlasmaComponents
import org.kde.plasma.plasma5support as Plasma5Support
import org.kde.kirigami as Kirigami

PlasmoidItem {
    id: root

    property string deviceState: "disconnected"
    property var percent: null
    property bool charging: false
    property string connectionMode: "none"
    property bool wiredUsbPresent: false
    property string activeSource: ""
    property bool activeIsWatch: false
    property bool isRefreshing: false

    readonly property string statusBinaryPath: decodeURIComponent(
        Qt.resolvedUrl("../bin/corsair-virtuoso-status")
            .toString()
            .replace(/^file:\/\//, "")
    )
    readonly property string quotedBinary: "'" + statusBinaryPath.replace(/'/g, "'\\''") + "'"
    readonly property string oneShotCommand: quotedBinary + " --json"
    readonly property int effectiveIntervalSeconds: Math.max(5, Number(Plasmoid.configuration.pollIntervalSeconds) || 10)
    readonly property string watchCommand: quotedBinary + " --json --watch-once --interval " + effectiveIntervalSeconds

    readonly property bool isVerticalPanel: Plasmoid.formFactor === PlasmaCore.Types.Vertical
    readonly property bool hasNumericPercent: typeof percent === "number" && percent >= 0 && percent <= 100
    readonly property bool autoHideEnabled: Plasmoid.configuration.hideWhenInactive !== false
    readonly property bool shouldHide: autoHideEnabled && (deviceState === "off_or_sleeping" || deviceState === "disconnected")
    readonly property bool isWiredMode: connectionMode === "wired"
    readonly property bool showStatusBadgeIcon: isWiredMode || deviceState === "charging"
    readonly property string statusBadgeIconName: isWiredMode ? "standard-connector" : "ac-adapter-symbolic"
    readonly property string statusBadgeIconFallback: isWiredMode ? "drive-removable-media-usb-symbolic" : "battery-full-charging-symbolic"

    readonly property color semanticColor: {
        if (deviceState === "charging" || deviceState === "charged") {
            return Kirigami.Theme.positiveTextColor
        }
        if (deviceState === "discharging" && hasNumericPercent) {
            if (percent <= 15) {
                return Kirigami.Theme.negativeTextColor
            }
            if (percent <= 30) {
                return Kirigami.Theme.neutralTextColor
            }
            return Kirigami.Theme.textColor
        }
        return Kirigami.Theme.disabledTextColor
    }

    readonly property string compactStatusText: {
        switch (deviceState) {
        case "charged":
            return "FULL"
        case "charging":
            return hasNumericPercent ? (percent + "%") : ""
        case "discharging":
            return hasNumericPercent ? (percent + "%") : "--"
        case "off_or_sleeping":
            return "SLEEP"
        default:
            return "OFF"
        }
    }

    readonly property string stateSubtitle: {
        switch (deviceState) {
        case "charged":
            return i18n("Fully Charged")
        case "charging":
            return wiredUsbPresent ? i18n("Charging via USB") : i18n("Charging (External)")
        case "discharging":
            return isWiredMode ? i18n("Wired USB") : i18n("2.4 GHz Slipstream")
        case "off_or_sleeping":
            return i18n("Asleep / Powered Off")
        default:
            return i18n("Receiver Disconnected")
        }
    }

    readonly property string fullHeadline: {
        switch (deviceState) {
        case "charged":
            return hasNumericPercent ? (percent + "%") : i18n("Full")
        case "charging":
            return hasNumericPercent ? (percent + "%") : i18n("Charging")
        case "discharging":
            return hasNumericPercent ? (percent + "%") : "--"
        case "off_or_sleeping":
            return i18n("Asleep")
        default:
            return i18n("Disconnected")
        }
    }

    readonly property real barFraction: {
        if (deviceState === "charged" || (deviceState === "charging" && !hasNumericPercent)) {
            return 1.0
        }
        if (hasNumericPercent && (deviceState === "charging" || deviceState === "discharging")) {
            return Math.max(0.0, Math.min(1.0, percent / 100.0))
        }
        return 0.0
    }

    function applyFallbackDisconnected() {
        deviceState = "disconnected"
        percent = null
        charging = false
        connectionMode = "none"
        wiredUsbPresent = false
    }

    function cancelActiveSource() {
        pollSafetyTimer.stop()
        watchArmTimer.stop()
        if (activeSource !== "") {
            executable.disconnectSource(activeSource)
            activeSource = ""
            activeIsWatch = false
        }
    }

    function scheduleWatch(delayMs) {
        watchArmTimer.interval = delayMs
        watchArmTimer.restart()
    }

    function startOneShot() {
        if (isRefreshing) {
            return
        }
        cancelActiveSource()
        isRefreshing = true
        activeSource = oneShotCommand
        activeIsWatch = false
        pollSafetyTimer.interval = 5000
        pollSafetyTimer.restart()
        executable.connectSource(activeSource)
    }

    function startWatch() {
        if (isRefreshing || activeSource !== "") {
            return
        }
        activeSource = watchCommand
        activeIsWatch = true
        pollSafetyTimer.interval = (effectiveIntervalSeconds + 10) * 1000
        pollSafetyTimer.restart()
        executable.connectSource(activeSource)
    }

    function refreshNow() {
        startOneShot()
    }

    preferredRepresentation: Plasmoid.formFactor === PlasmaCore.Types.Planar
        ? fullRepresentation
        : compactRepresentation

    Plasmoid.status: shouldHide
        ? PlasmaCore.Types.HiddenStatus
        : PlasmaCore.Types.ActiveStatus

    onShouldHideChanged: {
        if (shouldHide) {
            expanded = false
        }
    }

    toolTipMainText: i18n("Virtuoso XT")
    toolTipSubText: {
        if (hasNumericPercent && (deviceState === "charging" || deviceState === "discharging" || deviceState === "charged")) {
            return stateSubtitle + " • " + percent + "%"
        }
        return stateSubtitle
    }

    Plasma5Support.DataSource {
        id: executable
        engine: "executable"
        connectedSources: []

        onNewData: function(sourceName, data) {
            disconnectSource(sourceName)
            if (sourceName !== root.activeSource) {
                return
            }

            pollSafetyTimer.stop()
            root.activeSource = ""
            root.activeIsWatch = false
            root.isRefreshing = false

            var raw = (data && data["stdout"]) ? data["stdout"].trim() : ""
            if (!raw) {
                root.applyFallbackDisconnected()
                root.scheduleWatch(2000)
                return
            }

            try {
                var parsed = JSON.parse(raw)
                if (!parsed || typeof parsed.state !== "string") {
                    root.applyFallbackDisconnected()
                    root.scheduleWatch(2000)
                    return
                }
                root.deviceState = parsed.state
                root.percent = (typeof parsed.percent === "number") ? parsed.percent : null
                root.charging = Boolean(parsed.charging)
                root.connectionMode = (typeof parsed.mode === "string") ? parsed.mode : "none"
                root.wiredUsbPresent = Boolean(parsed.wired_usb_present)
                root.scheduleWatch(150)
            } catch (e) {
                root.applyFallbackDisconnected()
                root.scheduleWatch(2000)
            }
        }
    }

    Timer {
        id: watchArmTimer
        interval: 150
        running: false
        repeat: false
        onTriggered: root.startWatch()
    }

    Timer {
        id: pollSafetyTimer
        interval: 5000
        repeat: false
        onTriggered: {
            root.cancelActiveSource()
            root.isRefreshing = false
            root.scheduleWatch(2000)
        }
    }

    Connections {
        target: Plasmoid.configuration
        function onPollIntervalSecondsChanged() {
            if (root.activeIsWatch) {
                root.cancelActiveSource()
                root.scheduleWatch(150)
            }
        }
    }

    Component.onCompleted: root.startOneShot()
    Component.onDestruction: root.cancelActiveSource()

    compactRepresentation: Item {
        id: compactRoot

        readonly property bool showText: Plasmoid.configuration.showPercentageInPanel
        readonly property bool inEditMode: Boolean(Plasmoid.containment && Plasmoid.containment.corona && Plasmoid.containment.corona.editMode)
        readonly property bool hideCompact: root.shouldHide && !inEditMode

        clip: true
        implicitWidth: hideCompact ? 0 : (compactLayout.implicitWidth + Kirigami.Units.smallSpacing)
        implicitHeight: hideCompact ? 0 : (compactLayout.implicitHeight + Kirigami.Units.smallSpacing)
        Layout.minimumWidth: hideCompact ? 0 : (root.isVerticalPanel ? Kirigami.Units.iconSizes.small : compactLayout.implicitWidth + Kirigami.Units.smallSpacing)
        Layout.minimumHeight: hideCompact ? 0 : (root.isVerticalPanel ? compactLayout.implicitHeight + Kirigami.Units.smallSpacing : Kirigami.Units.iconSizes.small)
        Layout.preferredWidth: hideCompact ? 0 : (compactLayout.implicitWidth + Kirigami.Units.smallSpacing)
        Layout.preferredHeight: hideCompact ? 0 : (compactLayout.implicitHeight + Kirigami.Units.smallSpacing)
        Layout.maximumWidth: hideCompact ? 0 : Number.POSITIVE_INFINITY
        Layout.maximumHeight: hideCompact ? 0 : Number.POSITIVE_INFINITY

        GridLayout {
            id: compactLayout
            visible: !compactRoot.hideCompact
            anchors.centerIn: parent
            columns: root.isVerticalPanel ? 1 : 3
            rowSpacing: Math.round(Kirigami.Units.smallSpacing / 2)
            columnSpacing: Math.max(2, Math.round(Kirigami.Units.smallSpacing * 0.75))

            Kirigami.Icon {
                Layout.alignment: Qt.AlignCenter
                Layout.preferredWidth: Kirigami.Units.iconSizes.small
                Layout.preferredHeight: Kirigami.Units.iconSizes.small
                source: "audio-headset-symbolic"
                color: root.semanticColor
                isMask: true
            }

            PlasmaComponents.Label {
                visible: compactRoot.showText && root.compactStatusText !== ""
                Layout.alignment: Qt.AlignCenter
                text: root.compactStatusText
                color: root.semanticColor
                font.bold: true
                font.pointSize: root.isVerticalPanel ? Kirigami.Theme.smallFont.pointSize : Kirigami.Theme.defaultFont.pointSize
            }

            Kirigami.Icon {
                visible: root.showStatusBadgeIcon
                Layout.alignment: Qt.AlignCenter
                Layout.preferredWidth: Kirigami.Units.iconSizes.small
                Layout.preferredHeight: Kirigami.Units.iconSizes.small
                source: root.statusBadgeIconName
                fallback: root.statusBadgeIconFallback
                color: root.semanticColor
                isMask: true
            }
        }

        MouseArea {
            visible: !compactRoot.hideCompact
            enabled: !compactRoot.hideCompact
            anchors.fill: parent
            acceptedButtons: Qt.LeftButton | Qt.MiddleButton
            onClicked: function(mouse) {
                if (mouse.button === Qt.MiddleButton) {
                    root.refreshNow()
                } else {
                    root.expanded = !root.expanded
                }
            }
        }
    }

    fullRepresentation: Item {
        id: fullRoot

        readonly property bool isDesktop: Plasmoid.formFactor === PlasmaCore.Types.Planar
        readonly property int pad: Kirigami.Units.smallSpacing

        implicitWidth: Math.round(Kirigami.Units.gridUnit * 12.5)
        implicitHeight: fullLayout.implicitHeight + pad * 2
        Layout.minimumWidth: Math.round(Kirigami.Units.gridUnit * 11.5)
        Layout.preferredWidth: implicitWidth
        Layout.maximumWidth: isDesktop ? Number.POSITIVE_INFINITY : implicitWidth
        Layout.minimumHeight: implicitHeight
        Layout.preferredHeight: implicitHeight
        Layout.maximumHeight: isDesktop ? Number.POSITIVE_INFINITY : implicitHeight

        ColumnLayout {
            id: fullLayout
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.margins: fullRoot.pad
            spacing: Kirigami.Units.smallSpacing

            RowLayout {
                Layout.fillWidth: true
                spacing: Kirigami.Units.mediumSpacing

                Kirigami.Icon {
                    Layout.preferredWidth: Kirigami.Units.iconSizes.medium
                    Layout.preferredHeight: Kirigami.Units.iconSizes.medium
                    source: "audio-headset-symbolic"
                    color: root.semanticColor
                    isMask: true
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 0

                    Kirigami.Heading {
                        Layout.fillWidth: true
                        level: 4
                        text: i18n("Virtuoso XT")
                        elide: Text.ElideRight
                    }

                    PlasmaComponents.Label {
                        Layout.fillWidth: true
                        text: root.stateSubtitle
                        opacity: 0.75
                        font: Kirigami.Theme.smallFont
                        elide: Text.ElideRight
                    }
                }

                PlasmaComponents.ToolButton {
                    icon.name: "view-refresh"
                    enabled: !root.isRefreshing
                    onClicked: root.refreshNow()
                    PlasmaComponents.ToolTip.text: i18n("Refresh battery status")
                    PlasmaComponents.ToolTip.visible: hovered
                    PlasmaComponents.ToolTip.delay: Kirigami.Units.toolTipDelay
                }
            }

            RowLayout {
                Layout.fillWidth: true
                Layout.topMargin: Kirigami.Units.smallSpacing
                spacing: Kirigami.Units.smallSpacing

                Kirigami.Heading {
                    level: 1
                    text: root.fullHeadline
                    color: root.semanticColor
                }

                Kirigami.Icon {
                    visible: root.showStatusBadgeIcon
                    Layout.alignment: Qt.AlignVCenter
                    Layout.preferredWidth: Kirigami.Units.iconSizes.smallMedium
                    Layout.preferredHeight: Kirigami.Units.iconSizes.smallMedium
                    source: root.statusBadgeIconName
                    fallback: root.statusBadgeIconFallback
                    color: root.semanticColor
                    isMask: true
                }

                Item {
                    Layout.fillWidth: true
                }
            }

            Rectangle {
                id: track
                Layout.fillWidth: true
                Layout.preferredHeight: Kirigami.Units.smallSpacing * 1.5
                radius: height / 2
                color: Qt.rgba(Kirigami.Theme.textColor.r, Kirigami.Theme.textColor.g, Kirigami.Theme.textColor.b, 0.14)

                Rectangle {
                    anchors.left: parent.left
                    anchors.top: parent.top
                    anchors.bottom: parent.bottom
                    radius: parent.radius
                    width: parent.width * root.barFraction
                    color: root.semanticColor
                    opacity: (root.deviceState === "charging" && !root.hasNumericPercent) ? 0.45 : 1.0

                    Behavior on width {
                        NumberAnimation {
                            duration: Kirigami.Units.longDuration
                            easing.type: Easing.InOutCubic
                        }
                    }

                    Behavior on color {
                        ColorAnimation {
                            duration: Kirigami.Units.shortDuration
                        }
                    }

                    Behavior on opacity {
                        NumberAnimation {
                            duration: Kirigami.Units.shortDuration
                        }
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: true

                PlasmaComponents.Label {
                    Layout.fillWidth: true
                    font: Kirigami.Theme.smallFont
                    opacity: 0.65
                    text: {
                        if (root.isRefreshing) {
                            return i18n("Refreshing…")
                        }
                        if (root.isWiredMode) {
                            return i18n("Wired USB mode")
                        }
                        if (root.wiredUsbPresent) {
                            return i18n("USB cable connected")
                        }
                        if (root.connectionMode === "wireless") {
                            return i18n("Wireless receiver active")
                        }
                        return i18n("Click refresh to re-check")
                    }
                    elide: Text.ElideRight
                }
            }
        }
    }
}