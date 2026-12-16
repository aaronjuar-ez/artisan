import XCTest
import ArtisanCore

final class SettingsStoreTests: XCTestCase {

    /// A UserDefaults suite unique to one test, removed when the test ends.
    private func makeDefaults() -> (UserDefaults, String) {
        let suite = UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        addTeardownBlock {
            defaults.removePersistentDomain(forName: suite)
        }
        return (defaults, suite)
    }

    func testDefaultsWithoutStoredValues() {
        let (defaults, _) = makeDefaults()
        let store = SettingsStore(defaults: defaults)
        let core = defaultAnalysisSettings()

        XCTAssertEqual(store.unit, .celsius)
        XCTAssertEqual(store.smoothingWindow, Int(core.smoothingWindow))
        XCTAssertEqual(store.rorWindowSeconds, core.rorWindowS, accuracy: 1e-9)
        XCTAssertEqual(store.rorSmoothingWindow, Int(core.rorSmoothingWindow))
        XCTAssertEqual(store.sampleInterval, 1.0, accuracy: 1e-9)
        XCTAssertTrue(store.showRoR)
    }

    func testValuesPersistAcrossInstances() {
        let (defaults, _) = makeDefaults()
        let first = SettingsStore(defaults: defaults)
        first.unit = .fahrenheit
        first.smoothingWindow = 7
        first.rorWindowSeconds = 30
        first.rorSmoothingWindow = 5
        first.sampleInterval = 2.5
        first.showRoR = false

        let second = SettingsStore(defaults: defaults)
        XCTAssertEqual(second.unit, .fahrenheit)
        XCTAssertEqual(second.smoothingWindow, 7)
        XCTAssertEqual(second.rorWindowSeconds, 30, accuracy: 1e-9)
        XCTAssertEqual(second.rorSmoothingWindow, 5)
        XCTAssertEqual(second.sampleInterval, 2.5, accuracy: 1e-9)
        XCTAssertFalse(second.showRoR)
    }

    func testAnalysisSettingsMapsStoredValues() {
        let (defaults, _) = makeDefaults()
        let store = SettingsStore(defaults: defaults)
        store.unit = .fahrenheit
        store.smoothingWindow = 7
        store.rorWindowSeconds = 20
        store.rorSmoothingWindow = 4

        let settings = store.analysisSettings
        XCTAssertEqual(settings.unit, .fahrenheit)
        XCTAssertEqual(settings.smoothingWindow, 7)
        XCTAssertEqual(settings.rorWindowS, 20, accuracy: 1e-9)
        XCTAssertEqual(settings.rorSmoothingWindow, 4)
    }

    func testAnalysisSettingsClampsWindowsToAtLeastOne() {
        let (defaults, _) = makeDefaults()
        let store = SettingsStore(defaults: defaults)
        store.smoothingWindow = 0
        store.rorSmoothingWindow = -3

        XCTAssertEqual(store.analysisSettings.smoothingWindow, 1)
        XCTAssertEqual(store.analysisSettings.rorSmoothingWindow, 1)
    }

    func testResetToDefaultsRestoresAndPersists() {
        let (defaults, _) = makeDefaults()
        let fresh = SettingsStore(defaults: defaults)
        let defaultSnapshot = (
            fresh.unit, fresh.smoothingWindow, fresh.rorWindowSeconds,
            fresh.rorSmoothingWindow, fresh.sampleInterval, fresh.showRoR
        )

        let store = SettingsStore(defaults: defaults)
        store.unit = .fahrenheit
        store.smoothingWindow = 12
        store.rorWindowSeconds = 45
        store.rorSmoothingWindow = 9
        store.sampleInterval = 4
        store.showRoR = false

        store.resetToDefaults()
        XCTAssertEqual(store.unit, defaultSnapshot.0)
        XCTAssertEqual(store.smoothingWindow, defaultSnapshot.1)
        XCTAssertEqual(store.rorWindowSeconds, defaultSnapshot.2, accuracy: 1e-9)
        XCTAssertEqual(store.rorSmoothingWindow, defaultSnapshot.3)
        XCTAssertEqual(store.sampleInterval, defaultSnapshot.4, accuracy: 1e-9)
        XCTAssertEqual(store.showRoR, defaultSnapshot.5)

        let reopened = SettingsStore(defaults: defaults)
        XCTAssertEqual(reopened.unit, .celsius)
        XCTAssertEqual(reopened.smoothingWindow, defaultSnapshot.1)
        XCTAssertTrue(reopened.showRoR)
    }
}
