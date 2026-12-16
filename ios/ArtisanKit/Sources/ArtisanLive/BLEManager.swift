// CoreBluetooth central for thermometers and scales.
//
// Owns scanning, one connection at a time, and the byte decoding done by the Rust
// `DeviceProtocol`. Transport (CoreBluetooth) lives here; parsing lives in the core.
//
// Threading: the central uses the main queue, so every delegate callback runs on
// the main thread. The delegate methods are `nonisolated` and hop onto the main
// actor with `MainActor.assumeIsolated`. That is valid because they are already on
// the main thread.
import Foundation
import Observation
import CoreBluetooth
import ArtisanCore

/// A peripheral that matches a supported device, as listed in the scan sheet.
public struct DiscoveredDevice: Identifiable, Hashable, Sendable {
    /// The peripheral's identifier.
    public let id: UUID
    public var name: String
    public var rssi: Int
    public var kind: DeviceProtocolKind
    /// Device family from the core, e.g. "Acaia scale".
    public var kindName: String
    /// The matched GATT service (UUIDs as full uppercase strings).
    public var service: BleServiceSpec
    /// Advertised name as matched, nil if the device advertised none.
    public var advertisedName: String?
    /// Whether the device family delivers ET/BT for logging.
    public var providesTemperature: Bool
}

@MainActor
@Observable
public final class BLEManager: NSObject, CBCentralManagerDelegate, CBPeripheralDelegate {
    // MARK: Observed state

    /// Supported devices seen while scanning, sorted by name.
    public private(set) var discovered: [DiscoveredDevice] = []
    public private(set) var isScanning = false
    /// Readable reason Bluetooth cannot be used right now, nil when it can.
    public private(set) var bluetoothMessage: String? = "Starting Bluetooth…"

    /// Peripheral of the current connection (kept after a failure so the source can report it).
    public private(set) var connectedID: UUID?
    public private(set) var connection: LiveSourceState = .idle

    public private(set) var latestET: Double = .nan
    public private(set) var latestBT: Double = .nan
    public private(set) var weightGrams: Double?
    public private(set) var stableWeight = false
    public private(set) var batteryPercent: Int?

    // MARK: Internal state (not observed)

    @ObservationIgnored private var central: CBCentralManager?
    @ObservationIgnored private var peripherals: [UUID: CBPeripheral] = [:]
    @ObservationIgnored private var activePeripheral: CBPeripheral?
    @ObservationIgnored private var link: DiscoveredDevice?
    @ObservationIgnored private var proto: DeviceProtocol?
    /// Notify characteristics found and still waiting for notifications to turn on.
    @ObservationIgnored private var notifyChars: [CBUUID: CBCharacteristic] = [:]
    @ObservationIgnored private var pendingNotify: Set<CBUUID> = []
    /// Every characteristic of the connected peripheral, for writes by UUID.
    @ObservationIgnored private var characteristics: [CBUUID: CBCharacteristic] = [:]
    @ObservationIgnored private var pendingServices = 0
    @ObservationIgnored private var scanRequested = false
    @ObservationIgnored private var heartbeat: Task<Void, Never>?
    @ObservationIgnored private var timeout: Task<Void, Never>?
    /// Start of the connection clock; `LiveSample.timeS` values count from here.
    @ObservationIgnored private var epoch = ContinuousClock.now
    @ObservationIgnored private var lastTempTime: Double?

    override public init() {
        super.init()
    }

    // MARK: Public API

    /// Newest temperatures on the connection clock, nil until the first reading.
    public var latestSample: LiveSample? {
        guard let t = lastTempTime else { return nil }
        return LiveSample(timeS: t, et: latestET, bt: latestBT)
    }

    /// Seconds on the connection clock (same base as `latestSample`).
    public var now: Double {
        LiveClock.seconds(ContinuousClock.now - epoch)
    }

    public func startScan() {
        scanRequested = true
        ensureCentral()
        guard let c = central, c.state == .poweredOn, !isScanning else { return }
        // Scan everything: some devices (BlueDOT) advertise no service and match by
        // name only, so a service filter would hide them. handleDiscovery filters.
        c.scanForPeripherals(
            withServices: nil,
            options: [CBCentralManagerScanOptionAllowDuplicatesKey: true]
        )
        isScanning = true
    }

    public func stopScan() {
        scanRequested = false
        if isScanning { central?.stopScan() }
        isScanning = false
    }

    /// Connects to a discovered device, dropping any previous connection first.
    public func connect(_ id: UUID) {
        if connectedID == id, (connection == .connecting || connection == .connected) { return }

        ensureCentral()
        guard let c = central, c.state == .poweredOn else {
            connectedID = id
            connection = .failed(bluetoothMessage ?? "Bluetooth is not ready.")
            return
        }
        guard let device = discovered.first(where: { $0.id == id }),
              let peripheral = peripherals[id] else {
            connectedID = id
            connection = .failed("The device is out of range. Scan again.")
            return
        }
        disconnect()
        stopScan()

        connectedID = id
        activePeripheral = peripheral
        link = device
        proto = DeviceProtocol(kind: device.kind)
        peripheral.delegate = self
        epoch = ContinuousClock.now
        connection = .connecting
        c.connect(peripheral, options: nil)

        timeout = Task { [weak self] in
            try? await Task.sleep(for: .seconds(20))
            guard let self, !Task.isCancelled else { return }
            if self.connectedID == id, self.connection == .connecting {
                self.fail("No response from \(device.name). Keep it close and try again.")
            }
        }
    }

    /// Ends the current connection and forgets it.
    public func disconnect() {
        if let p = activePeripheral { central?.cancelPeripheralConnection(p) }
        teardownLink()
        activePeripheral = nil
        connectedID = nil
        connection = .idle
        resetReadings()
    }

    // MARK: Central

    private func ensureCentral() {
        if central == nil {
            central = CBCentralManager(delegate: self, queue: nil)
        }
    }

    private func handleState() {
        guard let c = central else { return }
        switch c.state {
        case .poweredOn:
            bluetoothMessage = nil
            if scanRequested { startScan() }
        case .poweredOff:
            bluetoothMessage = "Bluetooth is off. Turn it on to find devices."
        case .unauthorized:
            bluetoothMessage = "Artisan is not allowed to use Bluetooth. Allow it in Settings."
        case .unsupported:
            bluetoothMessage = "This device has no Bluetooth LE."
        case .resetting:
            bluetoothMessage = "Bluetooth is restarting…"
        case .unknown:
            bluetoothMessage = "Starting Bluetooth…"
        @unknown default:
            bluetoothMessage = "Bluetooth is unavailable."
        }
        if c.state != .poweredOn { isScanning = false }
    }

    private func handleDiscovery(_ peripheral: CBPeripheral, advertisementData: [String: Any], rssi: Int) {
        guard rssi != 127 else { return } // 127 means "unavailable" in CoreBluetooth
        let localName = (advertisementData[CBAdvertisementDataLocalNameKey] as? String) ?? peripheral.name
        let advertisedName = (localName?.isEmpty ?? true) ? nil : localName
        let serviceUUIDs = ((advertisementData[CBAdvertisementDataServiceUUIDsKey] as? [CBUUID]) ?? [])
            .map { fullUUID($0.uuidString) }
        // Manufacturer data starts with the 16-bit company identifier, little endian.
        var manufacturerKeys: [UInt16] = []
        if let data = advertisementData[CBAdvertisementDataManufacturerDataKey] as? Data, data.count >= 2 {
            manufacturerKeys.append(UInt16(data[data.startIndex]) | (UInt16(data[data.startIndex + 1]) << 8))
        }
        guard let match = matchBleDevice(
            advertisedName: advertisedName, serviceUuids: serviceUUIDs, manufacturerKeys: manufacturerKeys
        ) else { return }

        let descriptor = Self.descriptors.first(where: { $0.kind == match.kind })
        // Live logging can use thermometers and show scale weight. Colour meters
        // (ColorTrack, Lebrew) need their own readout and measure action: not in v1.
        guard let descriptor, descriptor.providesTemperature || descriptor.providesWeight else { return }
        let kindName = descriptor.name
        peripherals[peripheral.identifier] = peripheral
        let device = DiscoveredDevice(
            id: peripheral.identifier,
            name: advertisedName ?? kindName,
            rssi: rssi,
            kind: match.kind,
            kindName: kindName,
            service: match.service,
            advertisedName: advertisedName,
            providesTemperature: descriptor.providesTemperature
        )
        if let index = discovered.firstIndex(where: { $0.id == device.id }) {
            discovered[index] = device
        } else {
            discovered.append(device)
        }
        // Sort by name, not RSSI: RSSI changes every scan and would reshuffle the list.
        discovered.sort { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    }

    // MARK: Connection lifecycle

    private func isCurrent(_ p: CBPeripheral) -> Bool {
        p.identifier == activePeripheral?.identifier
    }

    /// Supported device families from the core (static table, read once).
    private static let descriptors = supportedDevices()

    private func handleConnected(_ p: CBPeripheral) {
        guard isCurrent(p), let link else { return }
        proto?.bindConnection(serviceUuid: link.service.serviceUuid, deviceName: link.advertisedName)
        // Name-only devices (no service UUID) need a full service discovery.
        p.discoverServices(link.service.serviceUuid.map { [CBUUID(string: $0)] })
    }

    private func handleServices(_ p: CBPeripheral, error: Error?) {
        guard isCurrent(p) else { return }
        if let error {
            fail("Could not read the device services: \(error.localizedDescription)")
            return
        }
        let services = p.services ?? []
        guard !services.isEmpty else {
            fail("The device offers no services.")
            return
        }
        pendingServices = services.count
        for service in services {
            p.discoverCharacteristics(nil, for: service)
        }
    }

    private func handleCharacteristics(_ p: CBPeripheral, service: CBService, error: Error?) {
        guard isCurrent(p) else { return }
        if let error {
            fail("Could not read the device data channel: \(error.localizedDescription)")
            return
        }
        guard let link else { return }
        let wanted = Set(link.service.notifyCharacteristics.map { CBUUID(string: $0) })
        for characteristic in service.characteristics ?? [] {
            characteristics[characteristic.uuid] = characteristic
            if wanted.contains(characteristic.uuid) { notifyChars[characteristic.uuid] = characteristic }
        }
        pendingServices -= 1
        guard pendingServices <= 0 else { return }

        guard !notifyChars.isEmpty else {
            fail("This device did not offer the expected data channel.")
            return
        }
        // The codec's initial writes happen once all notifications are on.
        pendingNotify = Set(notifyChars.keys)
        for characteristic in notifyChars.values {
            p.setNotifyValue(true, for: characteristic)
        }
    }

    private func handleNotificationState(_ p: CBPeripheral, _ characteristic: CBCharacteristic, error: Error?) {
        guard isCurrent(p), pendingNotify.contains(characteristic.uuid) else { return }
        if let error {
            fail("Could not listen to the device: \(error.localizedDescription)")
            return
        }
        guard characteristic.isNotifying, let proto else {
            fail("Could not listen to the device.")
            return
        }
        pendingNotify.remove(characteristic.uuid)
        guard pendingNotify.isEmpty else { return }
        // Called for name-only matches too (Artisan's Python forgot this for BlueDOT).
        for message in proto.onConnected() {
            write(message)
        }
        timeout?.cancel()
        timeout = nil
        connection = .connected
        startHeartbeat(proto.heartbeatIntervalS())
    }

    private func startHeartbeat(_ interval: Double) {
        heartbeat?.cancel()
        heartbeat = nil
        guard interval > 0 else { return }
        heartbeat = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(interval))
                guard !Task.isCancelled, let self else { return }
                for message in self.proto?.heartbeat() ?? [] {
                    self.write(message)
                }
            }
        }
    }

    private func handleValue(_ p: CBPeripheral, _ characteristic: CBCharacteristic, error: Error?) {
        guard isCurrent(p), error == nil, notifyChars[characteristic.uuid] != nil,
              let data = characteristic.value, let proto else { return }
        // Readings (including writes the codec asks for) are handled in order.
        for reading in proto.feed(characteristic: fullUUID(characteristic.uuid.uuidString), data: data) {
            apply(reading)
        }
    }

    private func apply(_ reading: DeviceReading) {
        switch reading {
        case let .beanTemperature(celsius):
            guard !celsius.isNaN else { return }
            latestBT = celsius
            lastTempTime = now
        case let .environmentTemperature(celsius):
            guard !celsius.isNaN else { return }
            latestET = celsius
            lastTempTime = now
        case let .weight(grams, stable):
            weightGrams = grams
            stableWeight = stable
        case let .battery(percent):
            batteryPercent = Int(percent)
        case let .send(message):
            write(message)
        case .timer, .color, .tareButton:
            break
        }
    }

    /// Performs a write the codec asked for, on the characteristic it names.
    private func write(_ message: BleWrite) {
        guard let p = activePeripheral,
              let c = characteristics[CBUUID(string: message.characteristic)] else { return }
        let canRespond = c.properties.contains(.write)
        let canSkip = c.properties.contains(.writeWithoutResponse)
        let type: CBCharacteristicWriteType =
            (message.withResponse && canRespond) || !canSkip ? .withResponse : .withoutResponse
        p.writeValue(message.data, for: c, type: type)
    }

    /// Ends a failed connection with a readable reason. The source reports it, and
    /// a running recording stops.
    private func fail(_ message: String) {
        timeout?.cancel()
        timeout = nil
        connection = .failed(message)
        if let p = activePeripheral { central?.cancelPeripheralConnection(p) }
        teardownLink()
    }

    private func teardownLink() {
        heartbeat?.cancel()
        heartbeat = nil
        timeout?.cancel()
        timeout = nil
        notifyChars = [:]
        pendingNotify = []
        characteristics = [:]
        proto?.onDisconnected()
        proto = nil
        pendingServices = 0
        lastTempTime = nil
    }

    private func resetReadings() {
        latestET = .nan
        latestBT = .nan
        weightGrams = nil
        stableWeight = false
        batteryPercent = nil
    }

    private func handleDisconnect(_ p: CBPeripheral) {
        guard isCurrent(p) else { return }
        teardownLink()
        if case .failed = connection { return } // keep the more specific reason
        connection = .failed("The device disconnected. Pick it again to reconnect.")
    }

    // MARK: CBCentralManagerDelegate

    public nonisolated func centralManagerDidUpdateState(_ central: CBCentralManager) {
        MainActor.assumeIsolated { self.handleState() }
    }

    public nonisolated func centralManager(
        _ central: CBCentralManager,
        didDiscover peripheral: CBPeripheral,
        advertisementData: [String: Any],
        rssi RSSI: NSNumber
    ) {
        MainActor.assumeIsolated {
            self.handleDiscovery(peripheral, advertisementData: advertisementData, rssi: RSSI.intValue)
        }
    }

    public nonisolated func centralManager(_ central: CBCentralManager, didConnect peripheral: CBPeripheral) {
        MainActor.assumeIsolated { self.handleConnected(peripheral) }
    }

    public nonisolated func centralManager(
        _ central: CBCentralManager,
        didFailToConnect peripheral: CBPeripheral,
        error: Error?
    ) {
        MainActor.assumeIsolated {
            guard self.isCurrent(peripheral) else { return }
            self.fail("Could not connect. Keep the device close and try again.")
        }
    }

    public nonisolated func centralManager(
        _ central: CBCentralManager,
        didDisconnectPeripheral peripheral: CBPeripheral,
        error: Error?
    ) {
        MainActor.assumeIsolated { self.handleDisconnect(peripheral) }
    }

    // MARK: CBPeripheralDelegate

    public nonisolated func peripheral(_ peripheral: CBPeripheral, didDiscoverServices error: Error?) {
        MainActor.assumeIsolated { self.handleServices(peripheral, error: error) }
    }

    public nonisolated func peripheral(
        _ peripheral: CBPeripheral,
        didDiscoverCharacteristicsFor service: CBService,
        error: Error?
    ) {
        MainActor.assumeIsolated {
            self.handleCharacteristics(peripheral, service: service, error: error)
        }
    }

    public nonisolated func peripheral(
        _ peripheral: CBPeripheral,
        didUpdateNotificationStateFor characteristic: CBCharacteristic,
        error: Error?
    ) {
        MainActor.assumeIsolated {
            self.handleNotificationState(peripheral, characteristic, error: error)
        }
    }

    public nonisolated func peripheral(
        _ peripheral: CBPeripheral,
        didUpdateValueFor characteristic: CBCharacteristic,
        error: Error?
    ) {
        MainActor.assumeIsolated {
            self.handleValue(peripheral, characteristic, error: error)
        }
    }
}

/// CoreBluetooth reports 16-bit UUIDs as "FFF0" and the core expects full UUIDs.
/// Expands 4- and 8-digit forms to the Bluetooth base UUID.
private func fullUUID(_ text: String) -> String {
    let upper = text.uppercased()
    switch upper.count {
    case 4: return "0000\(upper)-0000-1000-8000-00805F9B34FB"
    case 8: return "\(upper)-0000-1000-8000-00805F9B34FB"
    default: return upper
    }
}
