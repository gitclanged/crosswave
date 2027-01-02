import SwiftUI

/// The imported wave data, and the way there from an update file.
@MainActor
final class Setup: ObservableObject {
    /// Changes with each import, so that the picture starts again with the new data. Nil if there is none.
    @Published private(set) var pack: Pack?
    /// In percent, while an import runs.
    @Published private(set) var progress: Int?
    @Published var problem: Problem?

    struct Pack: Hashable {
        let url: URL
        let modified: Date
    }

    struct Problem {
        let message: String
        var details = ""
    }

    private let folder: URL
    private var coordinator: NSFileCoordinator?
    private var cancelled = false

    init() {
        folder = URL.applicationSupportDirectory.appending(path: "Crosswave", directoryHint: .isDirectory)
        look()
    }

    private func look() {
        let url = folder.appending(path: "wave.cwpack")
        let attributes = try? FileManager.default.attributesOfItem(atPath: url.path)
        pack = (attributes?[.modificationDate] as? Date).map { Pack(url: url, modified: $0) }
    }

    /// The pack holds data from the user's firmware, so it must not travel to iCloud with a backup.
    private func makeFolder() throws {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        var folder = folder
        try folder.setResourceValues(values)
    }

    func choose(_ update: URL) {
        guard progress == nil else { return }
        problem = nil
        do { try makeFolder() } catch {
            problem = Problem(message: "Crosswave can’t save the wave data. Check free space.", details: "\(error)")
            return
        }
        progress = 0
        cancelled = false
        Native.progress(.begin)
        // The only call from another thread is the one to cancel it, which is allowed.
        nonisolated(unsafe) let coordinator = NSFileCoordinator()
        self.coordinator = coordinator
        // iOS would stop the work when the screen turns off.
        UIApplication.shared.isIdleTimerDisabled = true
        Task {
            let monitor = Task {
                while !Task.isCancelled {
                    progress = min(max(Native.progress(.ask), 0), 100)
                    try? await Task.sleep(for: .milliseconds(100))
                }
            }
            let folder = folder
            let message = await withCheckedContinuation { done in
                DispatchQueue.global(qos: .userInitiated).async {
                    done.resume(returning: Self.read(update, into: folder, coordinator))
                }
            }
            monitor.cancel()
            UIApplication.shared.isIdleTimerDisabled = false
            self.coordinator = nil
            progress = nil
            let details = Native.details()
            if message.isEmpty {
                look()
            } else if !cancelled {
                problem = Problem(message: message, details: details)
            }
        }
    }

    func cancel() {
        cancelled = true
        Native.progress(.cancel)
        coordinator?.cancel()
    }

    /// The coordinator first fetches a file that is still in iCloud.
    private nonisolated static func read(_ update: URL, into folder: URL, _ coordinator: NSFileCoordinator) -> String {
        let access = update.startAccessingSecurityScopedResource()
        defer { if access { update.stopAccessingSecurityScopedResource() } }
        var message = "The update couldn’t be read. Try a local copy."
        var problem: NSError?
        coordinator.coordinate(readingItemAt: update, error: &problem) { file in
            message = Native.importUpdate(file, into: folder)
        }
        return message
    }
}
