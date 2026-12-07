import SwiftUI

#if os(macOS)
    import AppKit
    typealias PlatformView = NSView
#else
    import UIKit
    typealias PlatformView = UIView
#endif

/// The view libvlc renders into: created before the core's session, which
/// takes its address, and kept as long as the session (the core does not
/// retain it). libvlc adds its own view inside.
final class VideoSurface {
    let view: PlatformView

    init() {
        #if os(macOS)
            view = NSView()
            view.wantsLayer = true
            view.layer?.backgroundColor = NSColor.black.cgColor
        #else
            view = UIView()
            view.backgroundColor = .black
            view.isUserInteractionEnabled = false
        #endif
    }

    var handle: UInt64 {
        UInt64(UInt(bitPattern: Unmanaged.passUnretained(view).toOpaque()))
    }
}

#if os(macOS)
    struct VideoHost: NSViewRepresentable {
        let surface: VideoSurface

        func makeNSView(context: Context) -> NSView { surface.view }
        func updateNSView(_ view: NSView, context: Context) {}
    }
#else
    struct VideoHost: UIViewRepresentable {
        let surface: VideoSurface

        func makeUIView(context: Context) -> UIView { surface.view }
        func updateUIView(_ view: UIView, context: Context) {}
    }
#endif
