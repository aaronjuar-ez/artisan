// PUBLIC API CONTRACT of ArtisanLibrary. The owner implements it; keep these
// public names and signatures (adding is fine).
import Foundation
import Observation
import ArtisanCore

public enum LibraryError: Error, LocalizedError {
    case unsupportedFile(String)
    case core(String)
    case io(String)
    public var errorDescription: String? {
        switch self {
        case .unsupportedFile(let s): "Unsupported file: \(s)"
        case .core(let s): s
        case .io(let s): s
        }
    }
}

/// The user's roasts: profiles stored as `.alog` files in
/// Application Support/Roasts plus an `index.json` of [RoastRecord].
@Observable
@MainActor
public final class RoastLibrary {
    /// Sorted newest roast first.
    public private(set) var records: [RoastRecord] = []

    /// `directory` defaults to Application Support/Roasts; tests pass a temp dir.
    public init(directory: URL? = nil) {
        self.directory = directory ?? URL.applicationSupportDirectory.appending(path: "Roasts", directoryHint: .isDirectory)
    }
    public let directory: URL

    /// Loads the index from disk (creating the directory if needed).
    public func load() throws {}

    /// Imports an .alog/.json/.csv file (security-scoped URLs from the Files app or
    /// share sheet are handled). Returns the new record.
    @discardableResult
    public func importFile(at url: URL) throws -> RoastRecord { throw LibraryError.io("not implemented") }

    /// Imports raw bytes with a file name used for format detection.
    @discardableResult
    public func importData(_ data: Data, fileName: String) throws -> RoastRecord { throw LibraryError.io("not implemented") }

    /// Saves a profile produced by live logging. Returns the new record.
    @discardableResult
    public func add(profile: RoastProfile, sourceFileName: String = "") throws -> RoastRecord { throw LibraryError.io("not implemented") }

    /// Loads the stored profile of a record.
    public func profile(for record: RoastRecord) throws -> RoastProfile { throw LibraryError.io("not implemented") }

    /// Renames a roast (updates the profile title and the index).
    public func rename(_ record: RoastRecord, to title: String) throws {}

    public func delete(_ records: [RoastRecord]) throws {}

    /// Writes the record's profile in `format` to a temporary file named after the
    /// title, for ShareLink / the share sheet / "Save to Files".
    public func exportFile(for record: RoastRecord, format: FileFormat) throws -> URL { throw LibraryError.io("not implemented") }
}
