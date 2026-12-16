// Shared helpers on top of the generated UniFFI types. Owned by the coordinator;
// other modules may use but not edit this file.
import Foundation

extension EventKind: CaseIterable, Identifiable {
    public static var allCases: [EventKind] {
        [.charge, .dryEnd, .fcStart, .fcEnd, .scStart, .scEnd, .drop, .cool]
    }
    public var id: Self { self }
    /// Uppercase label from the core, e.g. "FC START".
    public var label: String { eventLabel(kind: self) }
}

extension TempUnit: CaseIterable, Identifiable {
    public static var allCases: [TempUnit] { [.celsius, .fahrenheit] }
    public var id: Self { self }
    public var symbol: String { self == .celsius ? "°C" : "°F" }
    /// "C" / "F", as stored in Artisan profiles and in UserDefaults.
    public var code: String { self == .celsius ? "C" : "F" }
    public init(code: String) { self = code.uppercased() == "F" ? .fahrenheit : .celsius }
}

extension FileFormat: CaseIterable, Identifiable {
    public static var allCases: [FileFormat] { [.alog, .json, .csv] }
    public var id: Self { self }
    public var fileExtension: String {
        switch self {
        case .alog: "alog"
        case .json: "json"
        case .csv: "csv"
        }
    }
}

extension RoastEventMark: Identifiable {
    public var id: EventKind { kind }
}

extension Phase: Identifiable {
    public var id: String { name }
}

extension Double {
    /// The core uses NaN for "no value".
    public var isMissing: Bool { isNaN || isInfinite }
    /// nil when missing.
    public var present: Double? { isMissing ? nil : self }
}

public enum Format {
    /// "212.4" (one decimal) or "—" for missing values.
    public static func temperature(_ value: Double, decimals: Int = 1) -> String {
        value.isMissing ? "—" : String(format: "%.\(decimals)f", value)
    }
    /// "12.3" degrees/min or "—".
    public static func ror(_ value: Double) -> String {
        value.isMissing ? "—" : String(format: "%.1f", value)
    }
    /// "m:ss" or "--:--".
    public static func duration(_ seconds: Double) -> String {
        formatDuration(seconds: seconds)
    }
    /// "45.2%" or "—".
    public static func percent(_ value: Double) -> String {
        value.isMissing ? "—" : String(format: "%.1f%%", value)
    }
    /// "250 g" or "—".
    public static func grams(_ value: Double) -> String {
        value.isMissing ? "—" : String(format: "%.0f g", value)
    }
}
