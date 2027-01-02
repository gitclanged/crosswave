import SwiftUI
import UniformTypeIdentifiers

/// The system's file picker. SwiftUI's own one can only open files in place, and that often fails in apps that were signed by
/// a sideloading tool. This one hands over a copy, which belongs to the app.
struct UpdatePicker: UIViewControllerRepresentable {
    let chosen: (URL) -> Void

    /// An app that claims the extension may give it a type of its own, which need not count as an ordinary file.
    private static var types: [UTType] {
        let claimed = ["pup", "PUP"].flatMap {
            UTType.types(tag: $0, tagClass: .filenameExtension, conformingTo: nil)
        }
        return [.item, .data, .content] + claimed
    }

    func makeCoordinator() -> Coordinator { Coordinator(chosen: chosen) }

    func makeUIViewController(context: Context) -> UIDocumentPickerViewController {
        let picker = UIDocumentPickerViewController(forOpeningContentTypes: Self.types, asCopy: true)
        picker.delegate = context.coordinator
        return picker
    }

    func updateUIViewController(_ picker: UIDocumentPickerViewController, context: Context) {}

    final class Coordinator: NSObject, UIDocumentPickerDelegate {
        private let chosen: (URL) -> Void

        init(chosen: @escaping (URL) -> Void) { self.chosen = chosen }

        func documentPicker(_ picker: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
            if let url = urls.first { chosen(url) }
        }
    }
}
