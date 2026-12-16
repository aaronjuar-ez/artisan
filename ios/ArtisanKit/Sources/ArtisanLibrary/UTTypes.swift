// Uniform type identifiers used by the library's file importer.
import UniformTypeIdentifiers

extension UTType {
    /// Artisan roast profile (`.alog`). Declared in the app's Info.plist as an imported type.
    public static let artisanProfile = UTType(importedAs: "org.artisan-scope.alog")

    /// Types the importer accepts, in the order they are offered.
    public static let artisanImportable: [UTType] = [
        UTType.artisanProfile,
        UTType.json,
        UTType.commaSeparatedText,
        UTType.tabSeparatedText,
        UTType.plainText,
    ]
}
