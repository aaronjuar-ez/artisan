// Metadata of a roast stored in the library. Owned by the coordinator.
import Foundation

public struct RoastRecord: Identifiable, Hashable, Codable, Sendable {
    public let id: UUID
    /// File name inside the library directory, always stored as `.alog`.
    public var fileName: String
    public var title: String
    /// Roast date from the profile, or the import date if the profile has none.
    public var roastDate: Date
    public var importedAt: Date
    /// CHARGE to DROP (or recorded duration), seconds; NaN if unknown.
    public var durationSeconds: Double
    public var beans: String
    /// "C" or "F": the unit the profile was recorded in.
    public var unitCode: String
    /// Original file name when imported, empty for recorded roasts.
    public var sourceFileName: String

    public init(id: UUID = UUID(), fileName: String, title: String, roastDate: Date,
                importedAt: Date = Date(), durationSeconds: Double, beans: String,
                unitCode: String, sourceFileName: String = "") {
        self.id = id
        self.fileName = fileName
        self.title = title
        self.roastDate = roastDate
        self.importedAt = importedAt
        self.durationSeconds = durationSeconds
        self.beans = beans
        self.unitCode = unitCode
        self.sourceFileName = sourceFileName
    }

    // NaN-safe Codable/Hashable: store NaN as nil.
    enum CodingKeys: String, CodingKey {
        case id, fileName, title, roastDate, importedAt, durationSeconds, beans, unitCode, sourceFileName
    }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(UUID.self, forKey: .id)
        fileName = try c.decode(String.self, forKey: .fileName)
        title = try c.decode(String.self, forKey: .title)
        roastDate = try c.decode(Date.self, forKey: .roastDate)
        importedAt = try c.decode(Date.self, forKey: .importedAt)
        durationSeconds = try c.decodeIfPresent(Double.self, forKey: .durationSeconds) ?? .nan
        beans = try c.decodeIfPresent(String.self, forKey: .beans) ?? ""
        unitCode = try c.decodeIfPresent(String.self, forKey: .unitCode) ?? "C"
        sourceFileName = try c.decodeIfPresent(String.self, forKey: .sourceFileName) ?? ""
    }
    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(fileName, forKey: .fileName)
        try c.encode(title, forKey: .title)
        try c.encode(roastDate, forKey: .roastDate)
        try c.encode(importedAt, forKey: .importedAt)
        try c.encodeIfPresent(durationSeconds.present, forKey: .durationSeconds)
        try c.encode(beans, forKey: .beans)
        try c.encode(unitCode, forKey: .unitCode)
        try c.encode(sourceFileName, forKey: .sourceFileName)
    }
    public static func == (a: Self, b: Self) -> Bool { a.id == b.id && a.fileName == b.fileName && a.title == b.title }
    public func hash(into h: inout Hasher) { h.combine(id) }
}
