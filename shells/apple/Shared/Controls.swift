import ConicCore
import SwiftUI

extension ConicCore.Rect {
    var cg: CGRect {
        CGRect(
            x: CGFloat(left), y: CGFloat(top), width: CGFloat(right - left), height: CGFloat(bottom - top))
    }
}

extension Hit {
    var center: CGPoint { CGPoint(x: rect.cg.midX, y: rect.cg.midY) }
}

extension View {
    func placed(_ hit: Hit, _ control: Control) -> some View {
        disabled(!control.enabled)
            .accessibilityLabel(control.label)
            .help(control.label)
            .position(hit.center)
    }
}

struct ControlIcon: View {
    let hit: Hit
    let control: Control
    var color: Color?

    var body: some View {
        IconView(
            name: control.icon ?? "", color: color ?? (control.enabled ? Theme.foreground : Theme.dimmed)
        )
        .frame(width: CGFloat(hit.icon), height: CGFloat(hit.icon))
        .frame(width: hit.rect.cg.width, height: hit.rect.cg.height)
        .contentShape(Circle())
    }
}

struct IconButton: View {
    let hit: Hit
    let control: Control
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            ControlIcon(hit: hit, control: control)
        }
        .buttonStyle(DiscStyle())
        .placed(hit, control)
    }
}

struct MenuButton<Content: View>: View {
    let hit: Hit
    let control: Control
    @ViewBuilder let content: () -> Content

    var body: some View {
        Menu(content: content) {
            ControlIcon(hit: hit, control: control)
        }
        .menuStyle(.button)
        .buttonStyle(DiscStyle())
        .menuIndicator(.hidden)
        .fixedSize()
        .placed(hit, control)
    }
}

struct DiscStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        DiscBody(configuration: configuration)
    }

    private struct DiscBody: View {
        let configuration: ButtonStyleConfiguration
        @Environment(\.isEnabled) private var enabled
        @State private var hovering = false

        var body: some View {
            configuration.label
                .background(
                    Circle()
                        .fill(configuration.isPressed ? Theme.pressed : Theme.hover)
                        .opacity(enabled && (hovering || configuration.isPressed) ? 1 : 0)
                )
                .onHover { hovering = $0 }
        }
    }
}

struct PlayButton: View {
    let hit: Hit
    let control: Control
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            ControlIcon(hit: hit, control: control, color: .black.opacity(control.enabled ? 1 : 0.4))
        }
        .buttonStyle(PlayStyle())
        .placed(hit, control)
    }

    private struct PlayStyle: ButtonStyle {
        func makeBody(configuration: Configuration) -> some View {
            PlayBody(configuration: configuration)
        }
    }

    private struct PlayBody: View {
        static let ring: CGFloat = 3
        let configuration: ButtonStyleConfiguration
        @Environment(\.isEnabled) private var enabled
        @State private var hovering = false

        var body: some View {
            let shade: Double = !enabled ? 1 : configuration.isPressed ? 0.8 : hovering ? 0.9 : 1
            configuration.label
                .background(
                    Circle()
                        .inset(by: Self.ring / 2)
                        .fill(Color(white: shade))
                        .overlay(
                            Circle()
                                .inset(by: Self.ring / 2)
                                .stroke(enabled ? Theme.accent : Theme.dimmed, lineWidth: Self.ring))
                )
                .onHover { hovering = $0 }
        }
    }
}

struct BarSlider: View {
    let hit: Hit
    let value: Float
    let enabled: Bool
    let knobAlways: Bool
    let dragging: Bool
    let label: String
    let valueText: String?
    let onChange: (Float) -> Void
    let onEnd: () -> Void
    @State private var hovering = false

    var body: some View {
        let track = hit.rect.cg
        let area = hit.area.cg
        let inset = track.minX - area.minX
        let fill = track.width * CGFloat(min(max(value, 0), 1))
        let active = dragging || hovering
        let knob: CGFloat = active ? 7 : 5
        ZStack(alignment: .topLeading) {
            Capsule()
                .fill(enabled ? Theme.track : Theme.trackDisabled)
                .frame(width: track.width, height: track.height)
                .offset(x: inset, y: track.minY - area.minY)
            if enabled {
                Capsule()
                    .fill(Theme.accent)
                    .frame(width: fill, height: track.height)
                    .offset(x: inset, y: track.minY - area.minY)
                if active || knobAlways {
                    Circle()
                        .fill(Theme.foreground)
                        .frame(width: 2 * knob, height: 2 * knob)
                        .offset(x: inset + fill - knob, y: track.midY - area.minY - knob)
                }
            }
        }
        .frame(width: area.width, height: area.height, alignment: .topLeading)
        .contentShape(Rectangle())
        .gesture(
            DragGesture(minimumDistance: 0)
                .onChanged { drag in
                    onChange(sliderValue(track: hit.rect, x: Float(area.minX + drag.location.x)))
                }
                .onEnded { _ in onEnd() }
        )
        .onHover { hovering = $0 }
        .allowsHitTesting(enabled)
        .accessibilityElement()
        .accessibilityLabel(label)
        .accessibilityValue(valueText.map { Text($0) } ?? Text(""))
        .position(x: area.midX, y: area.midY)
    }
}
