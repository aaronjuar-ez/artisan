import XCTest
import ArtisanCore

/// Tests of the Rust core through the UniFFI bindings. Semantics follow the
/// documentation in rust/crates/artisan-ffi/src/lib.rs.
final class CoreFFITests: XCTestCase {

    // MARK: Fixtures and formats

    func testEveryFixtureLoadsAndDetectsFormat() throws {
        for format in FileFormat.allCases {
            let data = try Fixture.data("profile1", format.fileExtension)
            XCTAssertEqual(detectFormat(fileName: "profile1.\(format.fileExtension)", data: data), format)
            let profile = try RoastProfile.fromBytes(data: data, format: format)
            XCTAssertGreaterThan(profile.summary().sampleCount, 0, "\(format)")
        }
    }

    func testSummaryTitleOfAlogAndJson() throws {
        for format in [FileFormat.alog, .json] {
            let profile = try RoastProfile.fromBytes(
                data: Fixture.data("profile1", format.fileExtension),
                format: format
            )
            XCTAssertEqual(profile.summary().title, "Guji Shakiso", "\(format)")
            XCTAssertEqual(profile.title(), "Guji Shakiso", "\(format)")
        }
    }

    func testDetectFormatRejectsGarbage() {
        XCTAssertNil(detectFormat(fileName: "notes.txt", data: Data("hello".utf8)))
    }

    // MARK: Analysis

    func testAnalysisOfAlogAndJson() throws {
        for format in [FileFormat.alog, .json] {
            let profile = try RoastProfile.fromBytes(
                data: Fixture.data("profile1", format.fileExtension),
                format: format
            )
            let analysis = profile.analyze(settings: defaultAnalysisSettings())
            let n = analysis.series.timeS.count
            XCTAssertGreaterThan(n, 0, "\(format)")
            XCTAssertEqual(analysis.series.et.count, n, "\(format)")
            XCTAssertEqual(analysis.series.bt.count, n, "\(format)")
            XCTAssertEqual(analysis.series.rorEt.count, n, "\(format)")
            XCTAssertEqual(analysis.series.rorBt.count, n, "\(format)")

            let kinds = Set(analysis.events.map(\.kind))
            XCTAssertTrue(kinds.contains(.charge), "\(format)")
            XCTAssertTrue(kinds.contains(.drop), "\(format)")

            XCTAssertEqual(analysis.phases.count, 3, "\(format)")
            let percentSum = analysis.phases.reduce(0) { $0 + $1.percent }
            XCTAssertEqual(percentSum, 100, accuracy: 1, "\(format)")

            XCTAssertTrue((10.0...30.0).contains(analysis.statistics.dtrPercent), "\(format)")
        }
    }

    func testFahrenheitSettingsGiveLargerTemperatures() throws {
        let profile = try RoastProfile.fromBytes(data: Fixture.data("profile1", "alog"), format: .alog)
        let celsius = profile.analyze(settings: defaultAnalysisSettings())

        var fahrenheitSettings = defaultAnalysisSettings()
        fahrenheitSettings.unit = .fahrenheit
        let fahrenheit = profile.analyze(settings: fahrenheitSettings)

        XCTAssertEqual(fahrenheit.unit, .fahrenheit)
        XCTAssertGreaterThan(fahrenheit.statistics.dropBt, celsius.statistics.dropBt)
        XCTAssertEqual(
            fahrenheit.statistics.dropBt,
            convertTemperature(value: celsius.statistics.dropBt, from: .celsius, to: .fahrenheit),
            accuracy: 0.5
        )
    }

    // MARK: Export and import

    func testExportReimportKeepsSampleCount() throws {
        for format in [FileFormat.alog, .json] {
            let original = try RoastProfile.fromBytes(
                data: Fixture.data("profile1", format.fileExtension),
                format: format
            )
            let exported = try original.export(format: format)
            XCTAssertFalse(exported.isEmpty, "\(format)")
            let reimported = try RoastProfile.fromBytes(data: exported, format: format)
            XCTAssertEqual(
                reimported.summary().sampleCount,
                original.summary().sampleCount,
                "\(format)"
            )
        }
    }

    func testImportingGarbageThrowsCoreError() {
        XCTAssertThrowsError(try RoastProfile.fromBytes(data: Data([0x00, 0xFF, 0x13, 0x37]), format: .alog))
    }

    // MARK: Helpers

    func testFormatDuration() {
        XCTAssertEqual(formatDuration(seconds: 75), "1:15")
        XCTAssertEqual(formatDuration(seconds: .nan), "--:--")
    }

    func testConvertTemperature() {
        XCTAssertEqual(convertTemperature(value: 100, from: .celsius, to: .fahrenheit), 212, accuracy: 1e-9)
        XCTAssertEqual(convertTemperature(value: 212, from: .fahrenheit, to: .celsius), 100, accuracy: 1e-9)
    }

    func testCoreVersionIsNotEmpty() {
        XCTAssertFalse(coreVersion().isEmpty)
    }

    // MARK: Live recording with the simulator

    func testRecorderWithSimulatorProducesAnalysableProfile() throws {
        let settings = defaultAnalysisSettings()
        let simulator = SimulatorDevice(unit: .celsius, seed: 42)
        let recorder = RoastRecorder(title: "Simulated roast", unit: .celsius)
        let events: [Double: EventKind] = [30: .charge, 270: .dryEnd, 540: .fcStart, 660: .drop]

        var last: LiveReadout?
        for t in stride(from: 0.0, through: 700.0, by: 2.0) {
            let sample = simulator.sample(timeS: t)
            last = recorder.pushSample(timeS: t, et: sample.et, bt: sample.bt, settings: settings)
            if let kind = events[t] {
                XCTAssertNotNil(recorder.markEvent(kind: kind), "\(kind)")
            }
        }

        XCTAssertEqual(recorder.sampleCount(), 351)
        let readout = try XCTUnwrap(last)
        XCTAssertTrue(readout.charged)
        XCTAssertTrue(readout.dropped)

        let analysis = recorder.analysis(settings: settings)
        XCTAssertEqual(analysis.phases.count, 3)
        XCTAssertFalse(analysis.series.timeS.isEmpty)
        XCTAssertEqual(analysis.series.bt.count, analysis.series.timeS.count)
    }

    func testRecorderToProfileExportsAndReimports() throws {
        let simulator = SimulatorDevice(unit: .celsius, seed: 7)
        let recorder = RoastRecorder(title: "Simulated roast", unit: .celsius)
        let settings = defaultAnalysisSettings()
        for t in stride(from: 0.0, through: 700.0, by: 2.0) {
            let sample = simulator.sample(timeS: t)
            _ = recorder.pushSample(timeS: t, et: sample.et, bt: sample.bt, settings: settings)
            if t == 30 { _ = recorder.markEvent(kind: .charge) }
            if t == 660 { _ = recorder.markEvent(kind: .drop) }
        }

        let profile = recorder.toProfile()
        let bytes = try profile.export(format: .alog)
        let reimported = try RoastProfile.fromBytes(data: bytes, format: .alog)
        XCTAssertEqual(reimported.summary().sampleCount, recorder.sampleCount())
    }
}
