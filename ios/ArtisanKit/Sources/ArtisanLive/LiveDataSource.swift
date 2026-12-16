// Live data sources for the logging screen.
//
// Design: POLLING. `LiveSession` runs one tick loop while a source is selected.
// On each tick it asks the source for its newest values with `latest()`. Sources
// never push into the session, so the session is the only writer of the
// `RoastRecorder`, and the sampling rate is one setting (`sampleInterval`) for
// every source.
//
// Clocks: each source has a monotonic clock `now` (seconds). `LiveSample.timeS`
// is on that clock. The session records time relative to the `now` it saw when
// recording started. `timeScale` is how fast the source clock runs relative to
// wall time: the simulator's speed factor, or 1 for real devices. The session
// ticks every `sampleInterval` source seconds.
//
// Units: sources always report Celsius. NaN means "no value".
import Foundation

/// One reading on a source's clock. Temperatures in °C, NaN when missing.
public struct LiveSample: Equatable, Sendable {
    public var timeS: Double
    public var et: Double
    public var bt: Double

    public init(timeS: Double, et: Double, bt: Double) {
        self.timeS = timeS
        self.et = et
        self.bt = bt
    }
}

/// Connection state of a source, as shown to the user.
public enum LiveSourceState: Equatable, Sendable {
    case idle
    case connecting
    case connected
    /// Readable reason, shown as is.
    case failed(String)
}

/// A thermometer, scale or simulator the live screen can read from.
@MainActor
public protocol LiveDataSource: AnyObject {
    /// Display name, e.g. "Simulator" or a device's advertised name.
    var name: String { get }
    var state: LiveSourceState { get }
    /// False for weight-only devices: the session refuses to record without ET/BT.
    var providesTemperature: Bool { get }
    /// Latest weight in grams, nil if the source has none.
    var weightGrams: Double? { get }
    /// Source clock in seconds, monotonic. Same base as `LiveSample.timeS`.
    var now: Double { get }
    /// Source seconds per wall second (simulator speed; 1 for real devices).
    var timeScale: Double { get }
    /// Begins delivering data. Simulator: restarts its clock at 0. Bluetooth:
    /// connects if not already connected. Safe to call more than once.
    func start()
    /// Releases the source. Bluetooth disconnects; the simulator does nothing.
    func stop()
    /// Newest values on the source clock, or nil if there are none yet.
    func latest() -> LiveSample?
}

/// Time helpers shared by the live sources.
enum LiveClock {
    static func seconds(_ duration: Duration) -> Double {
        let parts = duration.components
        return Double(parts.seconds) + Double(parts.attoseconds) * 1e-18
    }
}
