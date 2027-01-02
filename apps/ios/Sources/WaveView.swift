import OpenGLES
import SwiftUI

struct WaveView: UIViewRepresentable {
    let pack: URL
    /// Gets the details for a bug report.
    let failed: (String) -> Void

    func makeUIView(context: Context) -> WaveLayerView { WaveLayerView(pack: pack, failed: failed) }
    func updateUIView(_ view: WaveLayerView, context: Context) {}
    static func dismantleUIView(_ view: WaveLayerView, coordinator: ()) { view.close() }
}

/// Owns a layer, a context for OpenGL ES and a player from Rust. The player is made on `loader`, because the shaders take a
/// moment to compile. From then on, only the main thread uses it and the context.
final class WaveLayerView: UIView {
    private let pack: URL
    private let failed: (String) -> Void
    private let context = EAGLContext(api: .openGLES3)
    private let loader = DispatchQueue(label: "app.crosswave.loader", qos: .userInitiated)
    private var player: OpaquePointer?
    private var link: CADisplayLink?
    private var framebuffer: GLuint = 0
    private var renderbuffer: GLuint = 0
    private var size = (width: GLint(0), height: GLint(0))
    private var loading = false
    private var closed = false
    /// The state of the application says so too, but still does when iOS announces that the app comes back.
    private var inBackground = UIApplication.shared.applicationState == .background
    private let calendar = Calendar(identifier: .gregorian)

    override class var layerClass: AnyClass { CAEAGLLayer.self }

    init(pack: URL, failed: @escaping (String) -> Void) {
        self.pack = pack
        self.failed = failed
        super.init(frame: .zero)
        isAccessibilityElement = true
        // Until the first image, the view behind shows through.
        isOpaque = false
        layer.isOpaque = false
        (layer as? CAEAGLLayer)?.drawableProperties = [
            kEAGLDrawablePropertyRetainedBacking: false,
            kEAGLDrawablePropertyColorFormat: kEAGLColorFormatRGBA8,
        ]
        let center = NotificationCenter.default
        center.addObserver(
            self, selector: #selector(hide), name: UIApplication.didEnterBackgroundNotification, object: nil)
        center.addObserver(
            self, selector: #selector(comeBack), name: UIApplication.willEnterForegroundNotification, object: nil)
        center.addObserver(
            self, selector: #selector(powerChanged), name: .NSProcessInfoPowerStateDidChange, object: nil)
    }

    required init?(coder: NSCoder) { nil }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        guard let screen = window?.screen else { return }
        contentScaleFactor = screen.nativeScale
        load()
        setNeedsLayout()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        show()
    }

    private func load() {
        guard !loading, player == nil, !closed else { return }
        guard let context else { return failed("No OpenGL ES 3") }
        loading = true
        let path = pack.path
        loader.async { [weak self] in
            EAGLContext.setCurrent(context)
            let player = crosswave_player_new(path)
            // The main thread sees what this one has made only after it reached the graphics chip.
            glFinish()
            EAGLContext.setCurrent(nil)
            DispatchQueue.main.async {
                guard let self, !self.closed else {
                    if let player { crosswave_player_free(player) }
                    return
                }
                self.loading = false
                self.player = player
                if player == nil { self.failed(Native.details()) } else { self.show() }
            }
        }
    }

    /// Fits the buffers to the layer and starts to draw. Does nothing until all of it is there.
    private func show() {
        guard let context, let player, window != nil, !closed, bounds.width > 0, bounds.height > 0,
            !inBackground
        else { return }
        EAGLContext.setCurrent(context)
        guard fit(context) else { return fail("No buffer for the screen") }
        let saver = ProcessInfo.processInfo.isLowPowerModeEnabled
        crosswave_player_start(player, "", saver, size.width, size.height)
        if link == nil {
            let link = CADisplayLink(target: self, selector: #selector(refresh(_:)))
            // The wave moves slowly. Like on other phones, 60 images per second are enough without music.
            link.preferredFrameRateRange = CAFrameRateRange(minimum: 30, maximum: 60, preferred: 60)
            link.add(to: .main, forMode: .common)
            self.link = link
        }
    }

    private func fit(_ context: EAGLContext) -> Bool {
        let scale = contentScaleFactor
        let wanted = (GLint((bounds.width * scale).rounded()), GLint((bounds.height * scale).rounded()))
        if framebuffer != 0, abs(wanted.0 - size.width) <= 1, abs(wanted.1 - size.height) <= 1 { return true }
        if framebuffer == 0 {
            glGenFramebuffers(1, &framebuffer)
            glGenRenderbuffers(1, &renderbuffer)
        }
        glBindRenderbuffer(GLenum(GL_RENDERBUFFER), renderbuffer)
        guard let layer = layer as? CAEAGLLayer,
            context.renderbufferStorage(Int(GL_RENDERBUFFER), from: layer)
        else { return false }
        glBindFramebuffer(GLenum(GL_FRAMEBUFFER), framebuffer)
        glFramebufferRenderbuffer(
            GLenum(GL_FRAMEBUFFER), GLenum(GL_COLOR_ATTACHMENT0), GLenum(GL_RENDERBUFFER), renderbuffer)
        glGetRenderbufferParameteriv(GLenum(GL_RENDERBUFFER), GLenum(GL_RENDERBUFFER_WIDTH), &size.width)
        glGetRenderbufferParameteriv(GLenum(GL_RENDERBUFFER), GLenum(GL_RENDERBUFFER_HEIGHT), &size.height)
        return glCheckFramebufferStatus(GLenum(GL_FRAMEBUFFER)) == GLenum(GL_FRAMEBUFFER_COMPLETE)
    }

    @objc private func refresh(_ link: CADisplayLink) {
        guard let context, let player else { return }
        EAGLContext.setCurrent(context)
        let now = calendar.dateComponents([.year, .month, .day, .hour, .minute, .second], from: .now)
        let date = (now.year ?? 0) * 10000 + (now.month ?? 1) * 100 + (now.day ?? 1)
        let second = (now.hour ?? 0) * 3600 + (now.minute ?? 0) * 60 + (now.second ?? 0)
        let interval = link.targetTimestamp - link.timestamp
        let answer = crosswave_player_draw(
            player, framebuffer, UInt64(link.targetTimestamp * 1e9), Int32(date), Int32(second),
            interval > 0 ? Float(1 / interval) : 60)
        guard answer == 1 else {
            if answer < 0 { fail("") }
            return
        }
        glBindRenderbuffer(GLenum(GL_RENDERBUFFER), renderbuffer)
        if !isOpaque {
            // The alpha of the picture means nothing.
            isOpaque = true
            layer.isOpaque = true
        }
        context.presentRenderbuffer(Int(GL_RENDERBUFFER))
    }

    /// iOS ends apps that use the graphics chip in the background.
    @objc private func hide() {
        inBackground = true
        // If the player is still being made, this waits for it.
        loader.sync {}
        link?.invalidate()
        link = nil
        guard let context, let player else { return }
        crosswave_player_stop(player)
        EAGLContext.setCurrent(context)
        glFinish()
    }

    @objc private func comeBack() {
        inBackground = false
        show()
    }

    @objc private func powerChanged() {
        DispatchQueue.main.async { self.show() }
    }

    private func fail(_ reason: String) {
        link?.invalidate()
        link = nil
        failed([reason, Native.details()].filter { !$0.isEmpty }.joined(separator: "\n"))
    }

    /// Everything in OpenGL ES goes away with the context.
    func close() {
        closed = true
        link?.invalidate()
        link = nil
        if let player { crosswave_player_free(player) }
        player = nil
        if let context, EAGLContext.current() === context { EAGLContext.setCurrent(nil) }
    }
}
