// Sheet that lists nearby supported Bluetooth devices. Picking one calls `onSelect`
// and closes the sheet.
import SwiftUI
import ArtisanCore
import ArtisanDesign

struct DeviceScanView: View {
    let ble: BLEManager
    let onSelect: (DiscoveredDevice) -> Void

    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List {
                if let message = ble.bluetoothMessage {
                    Section {
                        Text(message)
                            .font(ArtisanFont.body)
                            .foregroundStyle(ArtisanColor.secondaryText)
                    }
                }

                Section {
                    if ble.discovered.isEmpty {
                        Text(emptyText)
                            .font(ArtisanFont.body)
                            .foregroundStyle(ArtisanColor.secondaryText)
                    }
                    ForEach(ble.discovered) { device in
                        Button {
                            onSelect(device)
                            dismiss()
                        } label: {
                            row(device)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("\(device.name), \(device.kindName)")
                        .accessibilityValue("Signal \(device.rssi) dBm")
                    }
                } header: {
                    Text("Nearby devices")
                        .font(ArtisanFont.label)
                        .foregroundStyle(ArtisanColor.secondaryText)
                }
            }
            .listStyle(.plain)
            .navigationTitle("Devices")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done") { dismiss() }
                }
                ToolbarItem(placement: .primaryAction) {
                    if ble.isScanning {
                        Button("Stop") { ble.stopScan() }
                    } else {
                        Button("Scan") { ble.startScan() }
                    }
                }
            }
            .task {
                ble.startScan()
            }
            .onDisappear {
                ble.stopScan()
            }
        }
    }

    private var emptyText: String {
        if ble.bluetoothMessage != nil { return "No devices yet." }
        return ble.isScanning
            ? "Scanning. Turn on the thermometer and keep it near the phone."
            : "Not scanning. Tap Scan to look for devices."
    }

    private func row(_ device: DiscoveredDevice) -> some View {
        HStack(alignment: .firstTextBaseline) {
            VStack(alignment: .leading, spacing: 2) {
                Text(device.name)
                    .font(ArtisanFont.body)
                    .foregroundStyle(ArtisanColor.text)
                Text(device.kindName)
                    .font(ArtisanFont.label)
                    .foregroundStyle(ArtisanColor.secondaryText)
            }
            Spacer(minLength: ArtisanSpacing.s)
            Text("\(device.rssi) dBm")
                .font(ArtisanFont.label)
                .monospacedDigit()
                .foregroundStyle(ArtisanColor.secondaryText)
        }
        .frame(minHeight: 44)
        .contentShape(Rectangle())
    }
}
