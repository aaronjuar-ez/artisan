// Demo source backed by the Rust roast simulator.
import Foundation
import Observation
import ArtisanCore

/// Simulated roast at 1x, 2x, 4x or 8x. Its clock is elapsed wall time times
/// `speed`, so a 12-minute roast takes 3 minutes at 4x.
@MainActor
@Observable
public final class SimulatorSource: LiveDataSource {
    public let name = "Simulator"
    public static let speeds = [1, 2, 4, 8]

    /// Simulated seconds per wall second. Changing it keeps `now` continuous.
    public var speed: Int = 1 {
        // Runs before the new value is stored, so `speed` is still the old one here.
        willSet { rebase() }
    }

    private let device = SimulatorDevice(unit: .celsius, seed: 7)
    @ObservationIgnored private var origin = ContinuousClock.now
    /// Wall seconds since `origin` and simulated seconds at the last speed change.
    @ObservationIgnored private var anchorWall: Double = 0
    @ObservationIgnored private var anchorSim: Double = 0

    public init() {}

    public var state: LiveSourceState { .connected }
    public var providesTemperature: Bool { true }
    public var weightGrams: Double? { nil }
    public var timeScale: Double { Double(speed) }

    public var now: Double { simulatedNow() }

    public func start() {
        origin = ContinuousClock.now
        anchorWall = 0
        anchorSim = 0
    }

    public func stop() {}

    public func latest() -> LiveSample? {
        let t = simulatedNow()
        let sample = device.sample(timeS: t)
        return LiveSample(timeS: t, et: sample.et, bt: sample.bt)
    }

    private func wallSeconds() -> Double {
        LiveClock.seconds(ContinuousClock.now - origin)
    }

    private func simulatedNow() -> Double {
        anchorSim + (wallSeconds() - anchorWall) * Double(speed)
    }

    /// Stores the current simulated time as the new anchor (called before a speed change).
    private func rebase() {
        let sim = simulatedNow()
        anchorSim = sim
        anchorWall = wallSeconds()
    }
}
