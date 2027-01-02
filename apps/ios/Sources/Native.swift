import Foundation

/// Swift's side of `crosswave.h`.
enum Native {
    enum Action: Int32 {
        case ask = 0
        case begin = 1
        case cancel = 2
    }

    @discardableResult
    static func progress(_ action: Action) -> Int { Int(crosswave_progress(action.rawValue)) }

    /// Returns what to tell the user, or an empty text if the import worked.
    static func importUpdate(_ update: URL, into folder: URL) -> String {
        text(crosswave_import(update.path, folder.path)) ?? "The update couldn’t be read. Try a local copy."
    }

    /// What went wrong since the last call.
    static func details() -> String { text(crosswave_error()) ?? "" }

    private static func text(_ pointer: UnsafeMutablePointer<CChar>?) -> String? {
        guard let pointer else { return nil }
        defer { crosswave_string_free(pointer) }
        return String(cString: pointer)
    }
}
