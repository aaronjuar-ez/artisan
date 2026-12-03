// The roast library: profiles stored as `.alog` files plus an `index.json` of
// `RoastRecord`s, both in `directory` (Application Support/Roasts by default).
// Public names and signatures follow the ArtisanLibrary API contract.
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

/// The user's roasts. Each roast is stored as `<uuid>.alog` in `directory`; the
/// metadata of all roasts is kept in `index.json` (a JSON array of `RoastRecord`).
///
/// All methods run on the main actor. Profile parsing and file writes are small
/// (a roast is tens of kilobytes), so they are done synchronously.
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

    // MARK: - Loading

    /// Loads the index from disk (creating the directory if needed). Records whose
    /// `.alog` file is missing are dropped. An unreadable index is moved aside to
    /// `index.corrupt.json` (the roast files themselves are left in place) and the
    /// error is thrown.
    public func load() throws {
        try ensureDirectory()
        let fm = FileManager.default
        guard fm.fileExists(atPath: indexURL.path) else {
            records = []
            return
        }
        let loaded: [RoastRecord]
        do {
            let data = try Data(contentsOf: indexURL)
            loaded = try makeDecoder().decode([RoastRecord].self, from: data)
        } catch {
            let corrupt = directory.appending(path: "index.corrupt.json")
            try? fm.removeItem(at: corrupt)
            try? fm.moveItem(at: indexURL, to: corrupt)
            records = []
            throw LibraryError.io("The roast index could not be read and was set aside: \(error.localizedDescription)")
        }
        let present = loaded.filter { fileExists(for: $0) }
        records = Self.sorted(present)
        if present.count != loaded.count {
            try saveIndex()
        }
    }

    // MARK: - Importing

    /// Imports an .alog/.json/.csv file (security-scoped URLs from the Files app or
    /// share sheet are handled). Returns the new record.
    ///
    /// A copy in the app's `Documents/Inbox` (where iOS places files opened from
    /// other apps) is removed after a successful import.
    @discardableResult
    public func importFile(at url: URL) throws -> RoastRecord {
        let accessing = url.startAccessingSecurityScopedResource()
        defer {
            if accessing { url.stopAccessingSecurityScopedResource() }
        }
        let data = try Self.readCoordinated(url)
        let record = try importData(data, fileName: url.lastPathComponent)
        #if os(iOS)
        if Self.isInInbox(url) {
            try? FileManager.default.removeItem(at: url)
        }
        #endif
        return record
    }

    /// Imports raw bytes with a file name used for format detection.
    @discardableResult
    public func importData(_ data: Data, fileName: String) throws -> RoastRecord {
        guard let format = detectFormat(fileName: fileName, data: data) else {
            throw LibraryError.unsupportedFile(fileName)
        }
        let profile = try coreCall { try RoastProfile.fromBytes(data: data, format: format) }
        return try ingest(profile,
                          sourceFileName: fileName,
                          fallbackTitle: Self.baseName(of: fileName, fallback: "Imported roast"))
    }

    /// Saves a profile produced by live logging. Returns the new record.
    @discardableResult
    public func add(profile: RoastProfile, sourceFileName: String = "") throws -> RoastRecord {
        try ingest(profile, sourceFileName: sourceFileName, fallbackTitle: "Untitled roast")
    }

    // MARK: - Reading and editing

    /// Loads the stored profile of a record.
    public func profile(for record: RoastRecord) throws -> RoastProfile {
        let data = try readFile(named: record.fileName)
        return try coreCall { try RoastProfile.fromBytes(data: data, format: .alog) }
    }

    /// Renames a roast (updates the profile title, rewrites the file and the index).
    public func rename(_ record: RoastRecord, to title: String) throws {
        let newTitle = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !newTitle.isEmpty else {
            throw LibraryError.core("A roast needs a title.")
        }
        guard let index = records.firstIndex(where: { $0.id == record.id }) else {
            throw LibraryError.io("This roast is no longer in the library.")
        }
        let current = records[index]
        let profile = try self.profile(for: current)
        profile.setTitle(title: newTitle)
        let data = try exportData(profile, format: .alog)

        // Keep the old bytes so the file can be restored if the index cannot be saved.
        let oldData = try? readFile(named: current.fileName)
        try write(data, to: fileURL(named: current.fileName))
        records[index].title = newTitle
        do {
            try saveIndex()
        } catch {
            records[index].title = current.title
            if let oldData {
                try? write(oldData, to: fileURL(named: current.fileName))
            }
            throw error
        }
    }

    /// Deletes roasts and their files. Files that cannot be removed stay listed;
    /// the first such error is thrown after the rest have been processed.
    public func delete(_ records: [RoastRecord]) throws {
        let ids = Set(records.map(\.id))
        var removed = Set<UUID>()
        var firstError: LibraryError?
        for target in self.records where ids.contains(target.id) {
            do {
                try removeFile(named: target.fileName)
                removed.insert(target.id)
            } catch let error as LibraryError {
                firstError = firstError ?? error
            }
        }
        self.records = Self.sorted(self.records.filter { !removed.contains($0.id) })
        try saveIndex()
        if let firstError { throw firstError }
    }

    /// Writes the record's profile in `format` to a temporary file named after the
    /// title, for ShareLink / the share sheet / "Save to Files".
    /// The file is written to `temporaryDirectory/Export/<title>.<ext>`.
    public func exportFile(for record: RoastRecord, format: FileFormat) throws -> URL {
        let profile = try self.profile(for: record)
        let data = try exportData(profile, format: format)
        let folder = FileManager.default.temporaryDirectory.appending(path: "Export", directoryHint: .isDirectory)
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        } catch {
            throw LibraryError.io("Could not prepare the export folder: \(error.localizedDescription)")
        }
        let url = folder.appending(path: "\(Self.sanitizedFileName(record.title)).\(format.fileExtension)")
        try write(data, to: url)
        return url
    }

    // MARK: - Ingest and storage

    /// Stores a parsed profile as a new `.alog` file and adds its record.
    private func ingest(_ profile: RoastProfile, sourceFileName: String, fallbackTitle: String) throws -> RoastRecord {
        let summary = profile.summary()
        let trimmed = summary.title.trimmingCharacters(in: .whitespacesAndNewlines)
        let title = trimmed.isEmpty ? fallbackTitle : trimmed
        if trimmed != title {
            profile.setTitle(title: title)
        }
        let data = try exportData(profile, format: .alog)
        try ensureDirectory()

        let id = UUID()
        let fileName = "\(id.uuidString).alog"
        try write(data, to: fileURL(named: fileName))

        let now = Date()
        let record = RoastRecord(
            id: id,
            fileName: fileName,
            title: title,
            roastDate: Self.parseRoastDate(summary.roastDate) ?? now,
            importedAt: now,
            durationSeconds: summary.durationS,
            beans: summary.beans,
            unitCode: summary.unit.code,
            sourceFileName: sourceFileName
        )
        let previous = records
        records = Self.sorted(records + [record])
        do {
            try saveIndex()
        } catch {
            records = previous
            try? removeFile(named: fileName)
            throw error
        }
        return record
    }

    private var indexURL: URL { directory.appending(path: "index.json") }

    private func fileURL(named fileName: String) -> URL {
        directory.appending(path: fileName)
    }

    private func fileExists(for record: RoastRecord) -> Bool {
        FileManager.default.fileExists(atPath: fileURL(named: record.fileName).path)
    }

    private func ensureDirectory() throws {
        do {
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        } catch {
            throw LibraryError.io("Could not create the roast library: \(error.localizedDescription)")
        }
    }

    private func saveIndex() throws {
        let data: Data
        do {
            data = try makeEncoder().encode(records)
        } catch {
            throw LibraryError.io("Could not encode the roast index: \(error.localizedDescription)")
        }
        try write(data, to: indexURL)
    }

    private func readFile(named fileName: String) throws -> Data {
        do {
            return try Data(contentsOf: fileURL(named: fileName))
        } catch {
            throw LibraryError.io("Could not read \(fileName): \(error.localizedDescription)")
        }
    }

    private func write(_ data: Data, to url: URL) throws {
        do {
            try data.write(to: url, options: .atomic)
        } catch {
            throw LibraryError.io("Could not save \(url.lastPathComponent): \(error.localizedDescription)")
        }
    }

    private func removeFile(named fileName: String) throws {
        let url = fileURL(named: fileName)
        guard FileManager.default.fileExists(atPath: url.path) else { return }
        do {
            try FileManager.default.removeItem(at: url)
        } catch {
            throw LibraryError.io("Could not delete \(fileName): \(error.localizedDescription)")
        }
    }

    private func exportData(_ profile: RoastProfile, format: FileFormat) throws -> Data {
        try coreCall { try profile.export(format: format) }
    }

    /// Runs a core call and maps its errors to `LibraryError`.
    private func coreCall<T>(_ body: () throws -> T) throws -> T {
        do {
            return try body()
        } catch let error as ArtisanError {
            throw Self.libraryError(from: error)
        }
    }

    private func makeEncoder() -> JSONEncoder {
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        return encoder
    }

    private func makeDecoder() -> JSONDecoder {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        return decoder
    }

    // MARK: - Helpers

    static func sorted(_ records: [RoastRecord]) -> [RoastRecord] {
        records.sorted { $0.roastDate > $1.roastDate }
    }

    /// Readable message for a core error.
    static func libraryError(from error: ArtisanError) -> LibraryError {
        switch error {
        case .Parse(let message):
            return LibraryError.core("This file could not be read as a roast. \(message)")
        case .UnsupportedFormat(let message):
            return LibraryError.unsupportedFile(message)
        case .Io(let message):
            return LibraryError.io(message)
        case .InvalidState(let message):
            return LibraryError.core(message)
        }
    }

    /// Reads a file that may be provided by a file provider (Files app, iCloud).
    private static func readCoordinated(_ url: URL) throws -> Data {
        var coordinationError: NSError?
        var outcome: Result<Data, Error>?
        NSFileCoordinator().coordinate(readingItemAt: url, options: [], error: &coordinationError) { readURL in
            outcome = Result { try Data(contentsOf: readURL) }
        }
        if let coordinationError {
            throw LibraryError.io("Could not read \(url.lastPathComponent): \(coordinationError.localizedDescription)")
        }
        guard let outcome else {
            throw LibraryError.io("Could not read \(url.lastPathComponent).")
        }
        do {
            return try outcome.get()
        } catch {
            throw LibraryError.io("Could not read \(url.lastPathComponent): \(error.localizedDescription)")
        }
    }

    #if os(iOS)
    /// True for files in the app's `Documents/Inbox`, where iOS copies files opened from other apps.
    static func isInInbox(_ url: URL) -> Bool {
        guard let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first else {
            return false
        }
        let inbox = documents.appending(path: "Inbox", directoryHint: .isDirectory).standardizedFileURL.path + "/"
        return url.standardizedFileURL.path.hasPrefix(inbox)
    }
    #endif

    /// File name without its extension, or `fallback` when that is empty.
    static func baseName(of fileName: String, fallback: String) -> String {
        let name = URL(fileURLWithPath: fileName).deletingPathExtension().lastPathComponent
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? fallback : trimmed
    }

    /// A title usable as a file name: no path separators or control characters,
    /// collapsed whitespace, at most 80 characters.
    static func sanitizedFileName(_ title: String) -> String {
        let forbidden = CharacterSet(charactersIn: "/\\:*?\"<>|%").union(.controlCharacters).union(.newlines)
        let replaced = title.components(separatedBy: forbidden).joined(separator: " ")
        let collapsed = replaced.split(whereSeparator: { $0.isWhitespace }).joined(separator: " ")
        let trimmed = String(collapsed.prefix(80)).trimmingCharacters(in: CharacterSet(charactersIn: ". "))
        return trimmed.isEmpty ? "Roast" : trimmed
    }

    /// Parses a profile's roast date: ISO 8601 with or without fractional seconds,
    /// or a local date-time / date-only string. Returns nil if none matches.
    static func parseRoastDate(_ text: String) -> Date? {
        let s = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !s.isEmpty else { return nil }
        let isoOptions: [ISO8601DateFormatter.Options] = [
            [.withInternetDateTime, .withFractionalSeconds],
            [.withInternetDateTime],
        ]
        for options in isoOptions {
            let formatter = ISO8601DateFormatter()
            formatter.formatOptions = options
            if let date = formatter.date(from: s) { return date }
        }
        // Local time without a zone, and date-only ("yyyy-MM-dd", read as local midnight).
        for pattern in ["yyyy-MM-dd'T'HH:mm:ss", "yyyy-MM-dd HH:mm:ss", "yyyy-MM-dd"] {
            let formatter = DateFormatter()
            formatter.locale = Locale(identifier: "en_US_POSIX")
            formatter.timeZone = .current
            formatter.dateFormat = pattern
            if let date = formatter.date(from: s) { return date }
        }
        return nil
    }
}
