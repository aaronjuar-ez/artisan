// `LiveDataSource` for one discovered Bluetooth device, backed by `BLEManager`.
import Foundation
import ArtisanCore

/// One Bluetooth device as a live source. The manager holds the single connection;
/// this wrapper answers only while the manager is connected to this device.
@MainActor
public final class BLEDeviceSource: LiveDataSource {
    public let name: String
    private let manager: BLEManager
    private let deviceID: UUID
    /// Whether this device family delivers ET/BT (scales and colour meters do not).
    public let providesTemperature: Bool

    public init(manager: BLEManager, device: DiscoveredDevice) {
        self.manager = manager
        self.deviceID = device.id
        self.providesTemperature = device.providesTemperature
        self.name = device.name
    }

    public var state: LiveSourceState {
        manager.connectedID == deviceID ? manager.connection : .idle
    }

    public var weightGrams: Double? {
        manager.connectedID == deviceID ? manager.weightGrams : nil
    }

    public var now: Double {
        manager.now
    }

    /// Real devices run at wall-clock speed.
    public var timeScale: Double { 1 }

    public func start() {
        manager.connect(deviceID)
    }

    public func stop() {
        guard manager.connectedID == deviceID else { return }
        manager.disconnect()
    }

    public func latest() -> LiveSample? {
        manager.connectedID == deviceID ? manager.latestSample : nil
    }
}
