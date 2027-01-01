import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import org.kde.kcmutils as KCM

KCM.SimpleKCM {
    id: root

    property alias cfg_pollIntervalSeconds: pollIntervalSpinBox.value
    property alias cfg_showPercentageInPanel: showPercentageCheckBox.checked
    property alias cfg_hideWhenInactive: hideWhenInactiveCheckBox.checked

    Kirigami.FormLayout {
        QQC2.SpinBox {
            id: pollIntervalSpinBox
            Kirigami.FormData.label: i18n("Poll interval:")
            from: 5
            to: 300
            stepSize: 5
            textFromValue: function(value, locale) {
                return i18n("%1 s", value)
            }
            valueFromText: function(text, locale) {
                var match = text.match(/\d+/)
                return match ? parseInt(match[0], 10) : pollIntervalSpinBox.value
            }
        }

        QQC2.CheckBox {
            id: showPercentageCheckBox
            Kirigami.FormData.label: i18n("Panel:")
            text: i18n("Show status text in panel")
        }

        QQC2.CheckBox {
            id: hideWhenInactiveCheckBox
            text: i18n("Hide when asleep or disconnected")
        }
    }
}