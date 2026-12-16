// App-wide user settings, persisted in UserDefaults. Owned by the coordinator.
// Inject with `.environment(settings)`, read with `@Environment(SettingsStore.self)`.
import Foundation
import Observation

@Observable
public final class SettingsStore {
    public var unit: TempUnit { didSet { save() } }
    /// Moving-average window for ET/BT, in samples (1 = off). Range 1...15.
    public var smoothingWindow: Int { didSet { save() } }
    /// RoR window in seconds. Range 5...60.
    public var rorWindowSeconds: Double { didSet { save() } }
    /// Moving-average window for RoR, in samples (1 = off). Range 1...15.
    public var rorSmoothingWindow: Int { didSet { save() } }
    /// Sampling interval for live logging, seconds. Range 0.5...5.
    public var sampleInterval: Double { didSet { save() } }
    /// Show RoR curves in charts.
    public var showRoR: Bool { didSet { save() } }

    @ObservationIgnored private let defaults: UserDefaults

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        let d = defaultAnalysisSettings()
        unit = TempUnit(code: defaults.string(forKey: Keys.unit) ?? d.unit.code)
        smoothingWindow = defaults.object(forKey: Keys.smoothing) as? Int ?? Int(d.smoothingWindow)
        rorWindowSeconds = defaults.object(forKey: Keys.rorWindow) as? Double ?? d.rorWindowS
        rorSmoothingWindow = defaults.object(forKey: Keys.rorSmoothing) as? Int ?? Int(d.rorSmoothingWindow)
        sampleInterval = defaults.object(forKey: Keys.sampleInterval) as? Double ?? 1.0
        showRoR = defaults.object(forKey: Keys.showRoR) as? Bool ?? true
    }

    /// Settings in the shape the Rust core expects.
    public var analysisSettings: AnalysisSettings {
        AnalysisSettings(
            unit: unit,
            smoothingWindow: UInt32(max(1, smoothingWindow)),
            rorWindowS: rorWindowSeconds,
            rorSmoothingWindow: UInt32(max(1, rorSmoothingWindow))
        )
    }

    public func resetToDefaults() {
        let d = defaultAnalysisSettings()
        unit = d.unit
        smoothingWindow = Int(d.smoothingWindow)
        rorWindowSeconds = d.rorWindowS
        rorSmoothingWindow = Int(d.rorSmoothingWindow)
        sampleInterval = 1.0
        showRoR = true
    }

    private func save() {
        defaults.set(unit.code, forKey: Keys.unit)
        defaults.set(smoothingWindow, forKey: Keys.smoothing)
        defaults.set(rorWindowSeconds, forKey: Keys.rorWindow)
        defaults.set(rorSmoothingWindow, forKey: Keys.rorSmoothing)
        defaults.set(sampleInterval, forKey: Keys.sampleInterval)
        defaults.set(showRoR, forKey: Keys.showRoR)
    }

    private enum Keys {
        static let unit = "settings.unit"
        static let smoothing = "settings.smoothingWindow"
        static let rorWindow = "settings.rorWindowSeconds"
        static let rorSmoothing = "settings.rorSmoothingWindow"
        static let sampleInterval = "settings.sampleInterval"
        static let showRoR = "settings.showRoR"
    }
}
