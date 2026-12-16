// PUBLIC API CONTRACT: the live logging screen (ArtisanLive).
import SwiftUI
import ArtisanCore
import ArtisanDesign
import ArtisanChart
import ArtisanLibrary
#if os(iOS)
import UIKit
#endif

/// Live logging: pick a source (simulator or a BLE device), start/stop, mark
/// events, see readouts and the growing chart, save to the library.
/// Reads `SettingsStore` from the environment.
///
/// Layout: portrait stacks source bar, readouts, chart, status, event buttons and
/// controls. Landscape puts the controls in a side column and gives the chart the
/// rest of the width.
@MainActor
public struct LiveRoastView: View {
    public init(library: RoastLibrary) {
        self.library = library
    }
    let library: RoastLibrary

    @Environment(SettingsStore.self) private var settings
    @State private var session = LiveSession()
    @State private var ble = BLEManager()
    @State private var simulator = SimulatorSource()
    @State private var sourceKind: SourceKind = .simulator
    @State private var showingDevices = false
    @State private var showingSave = false
    @State private var showingDiscard = false
    @State private var titleDraft = ""

    private enum SourceKind: Hashable {
        case simulator
        case bluetooth
    }

    public var body: some View {
        GeometryReader { geometry in
            if geometry.size.width > geometry.size.height {
                landscape
            } else {
                portrait
            }
        }
        .artisanScreen()
        .navigationTitle("Live")
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .task {
            session.attach(settings: settings)
            if session.source == nil {
                session.select(simulator)
            }
        }
        .sheet(
            isPresented: $showingDevices,
            onDismiss: {
                // Cancelling the sheet without picking a device keeps the simulator.
                if !(session.source is BLEDeviceSource) { sourceKind = .simulator }
            }
        ) {
            DeviceScanView(ble: ble) { device in
                session.select(BLEDeviceSource(manager: ble, device: device))
                sourceKind = .bluetooth
            }
        }
        .alert("Save roast", isPresented: $showingSave) {
            TextField("Title", text: $titleDraft)
            Button("Save") { save() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Name the roast before it goes to the library.")
        }
        .confirmationDialog("Discard this roast?", isPresented: $showingDiscard, titleVisibility: .visible) {
            Button("Discard", role: .destructive) { session.reset() }
        } message: {
            Text("The recorded readings will be lost.")
        }
    }

    // MARK: Layouts

    private var portrait: some View {
        VStack(spacing: 0) {
            sourceBar
            Hairline()
            readoutStrip
            Hairline()
            chartArea
            statusLine
            Hairline()
            eventButtons
                .padding(.vertical, ArtisanSpacing.s)
            Hairline()
            controls
        }
    }

    private var landscape: some View {
        HStack(spacing: 0) {
            VStack(spacing: 0) {
                sourceBar
                Hairline()
                readoutStrip
                Hairline()
                chartArea
                statusLine
            }
            Hairline(.vertical)
            ScrollView {
                VStack(spacing: 0) {
                    eventButtons
                        .padding(.vertical, ArtisanSpacing.s)
                    Hairline()
                    controls
                }
            }
            .frame(width: 240)
        }
    }

    // MARK: Source

    private var sourceBar: some View {
        HStack(spacing: ArtisanSpacing.s) {
            Picker("Source", selection: $sourceKind) {
                Text("Simulator").tag(SourceKind.simulator)
                Text("Bluetooth").tag(SourceKind.bluetooth)
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .frame(maxWidth: 240)
            // Changing source needs an idle session: a stopped roast is saved or discarded first.
            .disabled(session.state != .idle)
            .accessibilityLabel("Source")
            .onChange(of: sourceKind) { _, kind in
                chooseKind(kind)
            }

            if sourceKind == .simulator {
                Picker("Speed", selection: Binding(
                    get: { simulator.speed },
                    set: { simulator.speed = $0 }
                )) {
                    ForEach(SimulatorSource.speeds, id: \.self) { speed in
                        Text("\(speed)×").tag(speed)
                    }
                }
                .pickerStyle(.menu)
                .disabled(session.state == .recording)
                .accessibilityLabel("Simulator speed")
            } else {
                Button(session.source?.name ?? "Choose device") {
                    showingDevices = true
                }
                .buttonStyle(.artisan)
                .lineLimit(1)
                .disabled(session.state != .idle)
                .accessibilityHint("Scans for thermometers and scales")
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, ArtisanSpacing.m)
        .padding(.vertical, ArtisanSpacing.s)
    }

    private func chooseKind(_ kind: SourceKind) {
        switch kind {
        case .simulator:
            session.select(simulator)
        case .bluetooth:
            if !(session.source is BLEDeviceSource) {
                showingDevices = true
            }
        }
    }

    // MARK: Readouts

    private var readoutStrip: some View {
        let unit = session.unit.symbol
        return ViewThatFits(in: .horizontal) {
            HStack(alignment: .firstTextBaseline, spacing: ArtisanSpacing.l) {
                readoutItems(unit: unit)
            }
            VStack(alignment: .leading, spacing: ArtisanSpacing.s) {
                HStack(alignment: .firstTextBaseline, spacing: ArtisanSpacing.l) {
                    readoutItems(unit: unit, only: [.bt, .et, .time, .weight])
                }
                HStack(alignment: .firstTextBaseline, spacing: ArtisanSpacing.l) {
                    readoutItems(unit: unit, only: [.rorBT, .rorET])
                }
            }
        }
        .padding(.horizontal, ArtisanSpacing.m)
        .padding(.vertical, ArtisanSpacing.s)
    }

    private enum ReadoutItem: CaseIterable {
        case bt, et, rorBT, rorET, time, weight
    }

    @ViewBuilder
    private func readoutItems(unit: String, only items: [ReadoutItem] = ReadoutItem.allCases) -> some View {
        ForEach(items, id: \.self) { item in
            switch item {
            case .bt:
                readout("BT", Format.temperature(session.currentBT), unit: unit,
                        color: ArtisanColor.bt, spoken: "Bean temperature")
            case .et:
                readout("ET", Format.temperature(session.currentET), unit: unit,
                        color: ArtisanColor.et, spoken: "Environment temperature")
            case .rorBT:
                readout("ΔBT", Format.ror(session.rorBT), unit: "°/min",
                        color: ArtisanColor.btRoR, spoken: "Bean temperature rate of rise")
            case .rorET:
                readout("ΔET", Format.ror(session.rorET), unit: "°/min",
                        color: ArtisanColor.etRoR, spoken: "Environment temperature rate of rise")
            case .time:
                readout("Time", Format.duration(session.elapsed), spoken: "Elapsed time")
            case .weight:
                if let grams = session.source?.weightGrams {
                    readout("Weight", Format.grams(grams), spoken: "Weight")
                }
            }
        }
    }

    private func readout(_ label: String, _ value: String, unit: String = "",
                         color: Color? = nil, spoken: String) -> some View {
        ReadoutView(label: label, value: value, unit: unit, color: color)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(spoken)
            .accessibilityValue(value == "—" ? "No reading" : "\(value) \(unit)")
    }

    // MARK: Chart and status

    private var chartArea: some View {
        Group {
            if let analysis = session.analysis {
                RoastChartView(analysis: analysis, options: chartOptions)
            } else {
                Text(session.state == .idle ? "The chart appears when readings arrive." : "Waiting for readings…")
                    .font(ArtisanFont.body)
                    .foregroundStyle(ArtisanColor.secondaryText)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .frame(minHeight: 200)
        .padding(.horizontal, ArtisanSpacing.s)
        .accessibilityLabel("Roast chart")
    }

    private var chartOptions: RoastChartOptions {
        var options = RoastChartOptions.live
        options.showRoR = settings.showRoR
        return options
    }

    private var statusLine: some View {
        Text(statusText)
            .font(ArtisanFont.body)
            .foregroundStyle(ArtisanColor.secondaryText)
            .lineLimit(2)
            .frame(maxWidth: .infinity, minHeight: 24, alignment: .leading)
            .padding(.horizontal, ArtisanSpacing.m)
            .padding(.vertical, ArtisanSpacing.s)
            .accessibilityLabel("Status")
            .accessibilityValue(statusText)
    }

    private var statusText: String {
        if let message = session.message { return message }
        guard let source = session.source else { return "Choose a source to start." }
        switch source.state {
        case .failed(let text):
            return text
        case .connecting:
            return "Connecting to \(source.name)…"
        case .idle:
            return "Not connected."
        case .connected:
            break
        }
        if !source.providesTemperature {
            return "\(source.name) reports weight only. Choose a thermometer to record."
        }
        switch session.state {
        case .idle:
            return session.lastSample == nil ? "Waiting for readings…" : "Press Start when the beans are ready."
        case .recording:
            if session.readout == nil { return "Waiting for the first reading…" }
            return session.marked.contains(.charge) ? "" : "Mark CHARGE when the beans go in."
        case .stopped:
            return "Stopped. Save the roast or discard it."
        }
    }

    // MARK: Events and controls

    private var eventButtons: some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 104), spacing: 0)], spacing: 0) {
            ForEach(EventKind.allCases) { kind in
                let isMarked = session.marked.contains(kind)
                Button {
                    if session.mark(kind) { LiveHaptics.tap() }
                } label: {
                    Text(kind.label)
                        .frame(maxWidth: .infinity, minHeight: 44)
                }
                .buttonStyle(.artisan(active: isMarked))
                .disabled(!session.canMark(kind))
                .accessibilityLabel(kind.label)
                .accessibilityHint(isMarked ? "Already marked" : "Marks this event at the newest reading")
            }
        }
        .padding(.horizontal, ArtisanSpacing.s)
    }

    private var controls: some View {
        VStack(spacing: ArtisanSpacing.s) {
            if session.state == .stopped {
                HStack(spacing: ArtisanSpacing.s) {
                    Button("Discard") { showingDiscard = true }
                        .buttonStyle(.artisan)
                        .frame(maxWidth: .infinity, minHeight: 56)
                        .accessibilityHint("Deletes the readings of this roast")
                    Button("Save") {
                        titleDraft = LiveSession.defaultTitle()
                        showingSave = true
                    }
                    .buttonStyle(.artisan(active: true))
                    .frame(maxWidth: .infinity, minHeight: 56)
                    .accessibilityHint("Saves this roast to the library")
                }
            } else {
                Button {
                    if session.state == .recording {
                        session.stop()
                    } else {
                        session.start()
                    }
                } label: {
                    Text(session.state == .recording ? "Stop" : "Start")
                        .font(ArtisanFont.readout)
                        .frame(maxWidth: .infinity, minHeight: 56)
                }
                .buttonStyle(.artisan(active: session.state == .recording))
                .disabled(session.state == .idle && !session.canStart)
                .accessibilityLabel(session.state == .recording ? "Stop recording" : "Start recording")
            }

            Button("Undo mark") { session.undoLast() }
                .buttonStyle(.artisan)
                .frame(maxWidth: .infinity, minHeight: 44)
                .disabled(session.marked.isEmpty)
                .accessibilityHint("Removes the most recent event mark")
        }
        .padding(ArtisanSpacing.m)
    }

    // MARK: Actions

    private func save() {
        do {
            try session.save(to: library, title: titleDraft)
        } catch {
            session.report(error.localizedDescription)
        }
    }
}

/// Haptic feedback for event marks. Does nothing off iOS.
@MainActor
enum LiveHaptics {
    static func tap() {
        #if os(iOS)
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        #endif
    }
}
