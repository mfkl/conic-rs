import SwiftUI

enum Theme {
    static let foreground = Color.white
    static let dimmed = Color.white.opacity(0.38)
    static let track = Color.white.opacity(0.26)
    static let trackDisabled = Color.white.opacity(0.14)
    static let hover = Color.white.opacity(0.14)
    static let pressed = Color.white.opacity(0.26)
    static let accent = Color(red: 1, green: 0.533, blue: 0)

    static let time = Font.system(size: 13).monospacedDigit()
    static let title = Font.system(size: 16, weight: .semibold)
}
