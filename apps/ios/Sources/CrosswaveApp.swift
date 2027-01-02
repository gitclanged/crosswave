import SwiftUI

@main
struct CrosswaveApp: App {
    @StateObject private var setup = Setup()

    var body: some Scene {
        WindowGroup {
            ContentView().environmentObject(setup)
        }
    }
}
