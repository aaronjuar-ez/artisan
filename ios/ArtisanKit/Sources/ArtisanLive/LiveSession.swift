// The live recording state machine: idle -> recording -> stopped -> save or discard.
//
// A tick loop runs while a source is selected (polling; see LiveDataSource.swift).
// Each tick reads `source.latest()` for the display. While recording, a sample is
// pushed into the `RoastRecorder` once `sampleInterval` source-seconds have passed.
// Readings are recorded in the unit chosen at Start, so a saved roast keeps the
// unit the user was looking at.
import Foundation
import Observation
import ArtisanCore
import ArtisanLibrary
#if os(iOS)
import UIKit
#endif

public enum LiveSessionError: LocalizedError {
    case nothingToSave

    public var errorDescription: String? {
        switch self {
        case .nothingToSave:
            return "There are no readings to save yet."
        }
    }
}

@MainActor
@Observable
public final class LiveSession {
    public enum State: Equatable, Sendable {
        case idle
        case recording
        case stopped
    }

    // MARK: Observed state

    public private(set) var state: State = .idle
    public private(set) var source: LiveDataSource?
    /// Newest source reading in Celsius, for the display before and during recording.
    public private(set) var lastSample: LiveSample?
    /// Newest recorder readout (in `unit`) while a roast exists.
    public private(set) var readout: LiveReadout?
    /// Chart data; nil until the first reading is recorded.
    public private(set) var analysis: RoastAnalysis?
    /// Events marked in this roast.
    public private(set) var marked: Set<EventKind> = []
    /// Message for the user: why Start is refused, why recording stopped, or a save error.
    public private(set) var message: String?

    // MARK: Internal state (not observed)

    @ObservationIgnored private var settings: SettingsStore?
    @ObservationIgnored private var recorder: RoastRecorder?
    @ObservationIgnored private var recordUnit: TempUnit = .celsius
    @ObservationIgnored private var loop: Task<Void, Never>?
    /// Source clock value when recording started; recorder time is measured from here.
    @ObservationIgnored private var recordBase: Double = 0
    /// Source clock value of the last pushed sample.
    @ObservationIgnored private var lastPushedTime: Double = -.infinity
    /// Sampling interval captured when the recording started; Settings changes apply to the next roast.
    @ObservationIgnored private var recordInterval: Double = 1.0
    /// Marks in the order they were made, for undo.
    @ObservationIgnored private var history: [EventKind] = []
    @ObservationIgnored private var lastAnalysisAt: ContinuousClock.Instant?

    public init() {}

    /// Gives the session the user's settings. Call before `select` and `start`.
    public func attach(settings: SettingsStore) {
        self.settings = settings
    }

    // MARK: Display values

    /// Unit of the values shown: the recording unit while a roast exists, else the setting.
    public var unit: TempUnit {
        if recorder != nil { return recordUnit }
        return settings?.unit ?? .celsius
    }

    public var currentET: Double {
        readout?.et ?? convertFromCelsius(lastSample?.et)
    }

    public var currentBT: Double {
        readout?.bt ?? convertFromCelsius(lastSample?.bt)
    }

    public var rorET: Double { readout?.rorEt ?? .nan }
    public var rorBT: Double { readout?.rorBt ?? .nan }
    /// Seconds since CHARGE (or the first sample); NaN before any reading.
    public var elapsed: Double { readout?.elapsedS ?? .nan }

    /// Start is possible: a source that reports temperatures is connected.
    public var canStart: Bool {
        guard let source else { return false }
        return source.providesTemperature && source.state == .connected
    }

    /// Whether a marking button should be enabled now.
    public func canMark(_ kind: EventKind) -> Bool {
        guard state == .recording else { return false }
        return kind == .charge || marked.contains(.charge)
    }

    public static func defaultTitle(date: Date = .now) -> String {
        "Roast \(date.formatted(date: .abbreviated, time: .shortened))"
    }

    // MARK: Source

    /// Makes `newSource` the live source (nil clears it). Only allowed while idle, so a
    /// stopped roast is never dropped implicitly: it must be saved or discarded first.
    public func select(_ newSource: LiveDataSource?) {
        guard state == .idle else { return }
        source?.stop()
        source = newSource
        lastSample = nil
        message = nil
        newSource?.start()
        startLoop()
    }

    private func startLoop() {
        loop?.cancel()
        loop = nil
        guard source != nil else { return }
        // Hold only a weak reference across the sleep, so the loop does not keep the session alive.
        loop = Task { [weak self] in
            while !Task.isCancelled {
                let wait: Double
                if let session = self {
                    session.tick()
                    wait = session.tickSeconds
                } else {
                    return
                }
                try? await Task.sleep(for: .seconds(wait))
            }
        }
    }

    /// Wall seconds until the next tick. While recording, the tick is scheduled for when
    /// the next sample is due on the source clock, so fractional intervals (e.g. 1.5 s)
    /// are kept instead of being rounded up to the polling grid. Otherwise poll at one
    /// interval, at most once per second.
    private var tickSeconds: Double {
        let interval = state == .recording ? recordInterval : (settings?.sampleInterval ?? 1.0)
        let scale = max(source?.timeScale ?? 1, 0.001)
        if state == .recording, let source, lastPushedTime.isFinite {
            let due = lastPushedTime + interval - source.now
            return min(max(due / scale, 0.02), 1.0)
        }
        return min(max(interval / scale, 0.05), 1.0)
    }

    private func tick() {
        guard let source else { return }

        if state == .recording {
            switch source.state {
            case .failed(let text):
                stopRecording(reason: text)
                return
            case .idle:
                stopRecording(reason: "The source disconnected.")
                return
            case .connecting, .connected:
                break
            }
        }

        guard let sample = source.latest(), sample.timeS.isFinite else { return }
        lastSample = sample

        guard state == .recording, let recorder else { return }
        guard sample.timeS >= recordBase,
              sample.timeS - lastPushedTime >= 0.9 * recordInterval else { return }

        lastPushedTime = sample.timeS
        readout = recorder.pushSample(
            timeS: sample.timeS - recordBase,
            et: convertToRecordUnit(sample.et),
            bt: convertToRecordUnit(sample.bt),
            settings: recordingSettings
        )
        refreshAnalysis(force: false)
    }

    // MARK: Recording

    /// Starts a roast. Returns false, with `message` set, if the source cannot record.
    @discardableResult
    public func start() -> Bool {
        guard state == .idle else { return false }
        guard let source, let settings else {
            message = "Choose a source first."
            return false
        }
        guard source.providesTemperature else {
            message = "\(source.name) reports weight only. Choose a thermometer to record."
            return false
        }
        if case .failed(let text) = source.state {
            message = text
            return false
        }
        guard source.state == .connected else {
            message = "Connecting to \(source.name)…"
            return false
        }

        source.start() // simulator: restart clock at 0; Bluetooth: no-op while connected
        recordUnit = settings.unit
        let newRecorder = RoastRecorder(title: "", unit: recordUnit)
        // The core engine sizes its RoR windows from the nominal interval.
        recordInterval = settings.sampleInterval
        newRecorder.setSampleInterval(seconds: recordInterval)
        recorder = newRecorder
        recordBase = source.now
        lastPushedTime = -.infinity
        history = []
        marked = []
        readout = nil
        analysis = nil
        lastAnalysisAt = nil
        message = nil
        state = .recording
        setScreenAwake(true)
        return true
    }

    /// Ends the roast. Readings stay until the roast is saved or discarded.
    public func stop() {
        guard state == .recording else { return }
        state = .stopped
        setScreenAwake(false)
        refreshAnalysis(force: true)
    }

    private func stopRecording(reason: String) {
        stop()
        message = "\(reason) Save what was recorded or discard it."
    }

    /// Marks an event at the newest sample. CHARGE comes first; the others need it.
    @discardableResult
    public func mark(_ kind: EventKind) -> Bool {
        guard state == .recording, let recorder else { return false }
        if marked.contains(kind) { return true }
        guard kind == .charge || marked.contains(.charge) else {
            message = "Mark CHARGE first."
            return false
        }
        guard recorder.sampleCount() > 0 else {
            message = "Waiting for the first reading."
            return false
        }
        guard recorder.markEvent(kind: kind) != nil else {
            message = "\(kind.label) is not allowed here."
            return false
        }
        marked.insert(kind)
        history.append(kind)
        message = kind == .drop ? "Drop marked. Stop the recording when you are done." : nil
        refreshAnalysis(force: true)
        return true
    }

    /// Removes the most recent mark.
    public func undoLast() {
        guard state != .idle, let recorder, let kind = history.popLast() else { return }
        recorder.clearEvent(kind: kind)
        marked.remove(kind)
        message = nil
        refreshAnalysis(force: true)
    }

    // MARK: Saving and discarding

    /// Saves the stopped roast to the library and clears the session.
    @discardableResult
    public func save(to library: RoastLibrary, title: String) throws -> RoastRecord {
        guard state == .stopped, let recorder, recorder.sampleCount() > 0 else {
            throw LiveSessionError.nothingToSave
        }
        let trimmed = title.trimmingCharacters(in: .whitespacesAndNewlines)
        let profile = recorder.toProfile()
        profile.setTitle(title: trimmed.isEmpty ? Self.defaultTitle() : trimmed)
        let record = try library.add(profile: profile)
        reset()
        return record
    }

    /// Discards the roast in progress or stopped. The source stays selected.
    public func reset() {
        if state == .recording { setScreenAwake(false) }
        recorder = nil
        readout = nil
        analysis = nil
        marked = []
        history = []
        lastAnalysisAt = nil
        lastPushedTime = -.infinity
        message = nil
        state = .idle
    }

    /// Shows a message, for errors the view runs into (such as a failed save).
    public func report(_ text: String) {
        message = text
    }

    // MARK: Helpers

    private var recordingSettings: AnalysisSettings {
        var analysisSettings = settings?.analysisSettings ?? defaultAnalysisSettings()
        analysisSettings.unit = recordUnit
        return analysisSettings
    }

    /// Rebuilds the chart data, at most twice a second unless `force` is set.
    private func refreshAnalysis(force: Bool) {
        guard let recorder, recorder.sampleCount() > 0 else { return }
        let now = ContinuousClock.now
        if !force, let last = lastAnalysisAt, now - last < .milliseconds(500) { return }
        lastAnalysisAt = now
        analysis = recorder.analysis(settings: recordingSettings)
    }

    private func convertFromCelsius(_ value: Double?) -> Double {
        guard let value else { return .nan }
        return convertTemperature(value: value, from: .celsius, to: unit)
    }

    private func convertToRecordUnit(_ celsius: Double) -> Double {
        convertTemperature(value: celsius, from: .celsius, to: recordUnit)
    }

    private func setScreenAwake(_ awake: Bool) {
        #if os(iOS)
        UIApplication.shared.isIdleTimerDisabled = awake
        #endif
    }
}
