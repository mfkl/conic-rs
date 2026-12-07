import ConicCore
import SwiftUI

struct IconView: View {
    let name: String
    var color: Color = Theme.foreground

    var body: some View {
        let layers = icon(name: name)
        Canvas { context, size in
            let scale = min(size.width, size.height) / 24
            let transform = CGAffineTransform(scaleX: scale, y: scale)
            for layer in layers {
                let path = Self.path(layer.commands).applying(transform)
                if layer.fill {
                    context.fill(path, with: .color(color), style: FillStyle(eoFill: layer.evenOdd))
                }
                if layer.stroke > 0 {
                    let style = StrokeStyle(
                        lineWidth: CGFloat(layer.stroke) * scale, lineCap: Self.cap(layer.cap),
                        lineJoin: Self.join(layer.join))
                    context.stroke(path, with: .color(color), style: style)
                }
            }
        }
        .accessibilityHidden(true)
    }

    static func path(_ commands: [PathCommand]) -> Path {
        func point(_ p: IconPoint) -> CGPoint { CGPoint(x: CGFloat(p.x), y: CGFloat(p.y)) }
        var path = Path()
        for command in commands {
            switch command {
            case .moveTo(let to): path.move(to: point(to))
            case .lineTo(let to): path.addLine(to: point(to))
            case .cubicTo(let c1, let c2, let to):
                path.addCurve(to: point(to), control1: point(c1), control2: point(c2))
            case .close: path.closeSubpath()
            }
        }
        return path
    }

    static func cap(_ cap: LineCap) -> CGLineCap {
        switch cap {
        case .round: return .round
        case .flat: return .butt
        case .square: return .square
        }
    }

    static func join(_ join: LineJoin) -> CGLineJoin {
        switch join {
        case .round: return .round
        case .miter: return .miter
        case .bevel: return .bevel
        }
    }
}
