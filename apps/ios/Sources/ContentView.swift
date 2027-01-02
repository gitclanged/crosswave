import SwiftUI
import UniformTypeIdentifiers

struct ContentView: View {
    @EnvironmentObject private var setup: Setup
    @State private var choosing = false
    @State private var showsControls = true

    var body: some View {
        ZStack {
            LinearGradient(colors: [.sky, .sea], startPoint: .top, endPoint: .bottom).ignoresSafeArea()
            if let pack = setup.pack {
                WaveView(pack: pack.url) { details in
                    setup.problem = .init(message: "The wave can’t be drawn right now.", details: details)
                    showsControls = true
                }
                .id(pack)
                .ignoresSafeArea()
                .accessibilityLabel("Preview of the wave")
                .onTapGesture { withAnimation { showsControls.toggle() } }
                if showsControls || setup.progress != nil {
                    controls.frame(maxHeight: .infinity, alignment: .bottom)
                }
            } else {
                ScrollView { welcome }.scrollBounceBehavior(.basedOnSize)
            }
        }
        .preferredColorScheme(.dark)
        .statusBarHidden(setup.pack != nil && !showsControls)
        .persistentSystemOverlays(setup.pack != nil && !showsControls ? .hidden : .automatic)
        .fileImporter(isPresented: $choosing, allowedContentTypes: [.item]) { result in
            switch result {
            case .success(let file): setup.choose(file)
            case .failure(let error):
                setup.problem = .init(message: "The file couldn’t be opened.", details: error.localizedDescription)
            }
        }
    }

    private var welcome: some View {
        VStack(alignment: .leading, spacing: 20) {
            Text("Crosswave").font(.largeTitle.bold())
            Text("Crosswave makes the wave from your own PS3 update file. The file stays on your device.")
            Text("1. Download the update from the PlayStation page. It is called PS3UPDAT.PUP.")
            Link("Open PlayStation page", destination: .playStation).buttonStyle(.bordered)
            Text("2. Choose the file. Safari saves it in Downloads.")
            importer
        }
        .frame(maxWidth: 480, alignment: .leading)
        .padding(24)
    }

    private var controls: some View {
        VStack(spacing: 12) {
            importer
            Text("Tap the picture to hide this.").font(.footnote).foregroundStyle(.secondary)
        }
        .frame(maxWidth: 480)
        .padding()
        .background(.ultraThinMaterial, in: .rect(cornerRadius: 20))
        .padding()
    }

    @ViewBuilder private var importer: some View {
        if let progress = setup.progress {
            ProgressView(value: Double(progress), total: 100) { Text("Checking the update… \(progress) %") }
            Button("Cancel", role: .cancel) { setup.cancel() }.buttonStyle(.bordered)
        } else {
            Button(setup.pack == nil ? "Choose file" : "Choose another update file") { choosing = true }
                .buttonStyle(.borderedProminent)
        }
        if let problem = setup.problem {
            Text(problem.message).foregroundStyle(.orange)
            if !problem.details.isEmpty {
                Text(problem.details).font(.footnote.monospaced()).textSelection(.enabled)
            }
        }
    }
}

private extension Color {
    static let sky = Color(red: 0.09, green: 0.18, blue: 0.31)
    static let sea = Color(red: 0.25, green: 0.47, blue: 0.58)
}

private extension URL {
    static let playStation = URL(
        string: "https://www.playstation.com/en-us/support/hardware/ps3/system-software/")!
}
