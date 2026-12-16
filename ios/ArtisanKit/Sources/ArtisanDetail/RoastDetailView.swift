// PUBLIC API CONTRACT: the roast detail screen.
import SwiftUI
import ArtisanCore
import ArtisanDesign
import ArtisanChart
import ArtisanLibrary

/// Chart, readouts (at the cursor/end), events, phases and statistics for one roast,
/// plus export/share. Reads `SettingsStore` from the environment.
public struct RoastDetailView: View {
    public init(record: RoastRecord, library: RoastLibrary) {
        self.record = record
        self.library = library
    }

    let record: RoastRecord
    let library: RoastLibrary

    @Environment(SettingsStore.self) private var settings
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    #endif

    /// Profile kept for the current record so that changing settings only re-analyzes.
    @State private var loaded: LoadedProfile?
    @State private var summary: ProfileSummary?
    @State private var analysis: RoastAnalysis?
    @State private var loadError: String?
    /// Cursor time in the chart's time base (seconds, relative to CHARGE), set by dragging.
    @State private var selectedTime: Double?
    @State private var exportURLs: [FileFormat: URL] = [:]
    @State private var showRename = false
    @State private var renameText = ""
    @State private var renameError: String?

    /// The record as the library holds it now (its title changes after a rename).
    private var current: RoastRecord {
        library.records.first { $0.id == record.id } ?? record
    }

    public var body: some View {
        GeometryReader { proxy in
            mainContent(size: proxy.size)
        }
        .artisanScreen()
        .navigationTitle(current.title)
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .toolbar { toolbarContent }
        .task(id: record.id) {
            prepareExports()
        }
        .task(id: AnalysisKey(recordID: record.id, settings: settings.analysisSettings)) {
            reloadAnalysis()
        }
        .sheet(isPresented: $showRename) {
            renameSheet
        }
    }

    // MARK: - Loading

    private func reloadAnalysis() {
        do {
            let profile = try loadedProfile()
            analysis = profile.analyze(settings: settings.analysisSettings)
            loadError = nil
        } catch {
            loadError = "Could not load this roast. \(error.localizedDescription)"
        }
    }

    private func loadedProfile() throws -> RoastProfile {
        if let loaded, loaded.recordID == record.id {
            return loaded.profile
        }
        let profile = try library.profile(for: current)
        summary = profile.summary()
        loaded = LoadedProfile(recordID: record.id, profile: profile)
        return profile
    }

    /// Writes the export files once per roast so ShareLink has URLs to present.
    private func prepareExports() {
        var urls: [FileFormat: URL] = [:]
        for format in FileFormat.allCases {
            if let url = try? library.exportFile(for: current, format: format) {
                urls[format] = url
            }
        }
        exportURLs = urls
    }

    // MARK: - Top bar

    @ToolbarContentBuilder
    private var toolbarContent: some ToolbarContent {
        ToolbarItemGroup(placement: .primaryAction) {
            Menu {
                ForEach(FileFormat.allCases) { format in
                    if let url = exportURLs[format] {
                        ShareLink(item: url) {
                            Text(shareTitle(format))
                        }
                    }
                }
            } label: {
                Label("Share", systemImage: "square.and.arrow.up")
            }
            .disabled(exportURLs.isEmpty)

            Button("Rename", systemImage: "pencil") {
                renameText = current.title
                renameError = nil
                showRename = true
            }
        }
    }

    private func shareTitle(_ format: FileFormat) -> String {
        switch format {
        case .alog: return "Artisan .alog"
        case .json: return "JSON"
        case .csv: return "CSV"
        }
    }

    private var renameSheet: some View {
        NavigationStack {
            Form {
                TextField("Title", text: $renameText)
                if let renameError {
                    Text(renameError)
                        .font(ArtisanFont.label)
                        .foregroundStyle(ArtisanColor.secondaryText)
                }
            }
            .navigationTitle("Rename")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { showRename = false }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") { commitRename() }
                        .disabled(renameText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
    }

    private func commitRename() {
        let title = renameText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !title.isEmpty else { return }
        do {
            try library.rename(current, to: title)
            showRename = false
            renameError = nil
            prepareExports()
        } catch {
            renameError = error.localizedDescription
        }
    }

    // MARK: - Layout

    /// Regular width (iPad, landscape, macOS): chart beside a details column.
    /// Compact width (iPhone portrait): chart, then collapsible sections below.
    @ViewBuilder
    private func mainContent(size: CGSize) -> some View {
        if let analysis {
            if isRegularWidth {
                regularLayout(analysis)
            } else {
                compactLayout(analysis, height: size.height)
            }
        } else if let loadError {
            Text(loadError)
                .font(ArtisanFont.body)
                .foregroundStyle(ArtisanColor.secondaryText)
                .padding(ArtisanSpacing.m)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        } else {
            Text("Loading")
                .font(ArtisanFont.body)
                .foregroundStyle(ArtisanColor.secondaryText)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private var isRegularWidth: Bool {
        #if os(iOS)
        return horizontalSizeClass == .regular
        #else
        return true
        #endif
    }

    private func regularLayout(_ analysis: RoastAnalysis) -> some View {
        HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: ArtisanSpacing.m) {
                readoutStrip(analysis)
                chart(analysis)
                    .frame(minHeight: 260, maxHeight: .infinity)
            }
            .padding(ArtisanSpacing.m)
            .frame(maxWidth: .infinity, maxHeight: .infinity)

            Hairline(.vertical)

            ScrollView {
                detailsColumn(analysis)
                    .padding(ArtisanSpacing.m)
            }
            .frame(width: 320)
        }
    }

    private func compactLayout(_ analysis: RoastAnalysis, height: CGFloat) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: ArtisanSpacing.l) {
                readoutStrip(analysis)
                chart(analysis)
                    .frame(height: max(260, height * 0.45))
                detailsColumn(analysis)
            }
            .padding(ArtisanSpacing.m)
        }
    }

    private func chart(_ analysis: RoastAnalysis) -> some View {
        RoastChartView(
            analysis: analysis,
            options: RoastChartOptions(showRoR: settings.showRoR),
            selectedTime: $selectedTime
        )
    }

    private func detailsColumn(_ analysis: RoastAnalysis) -> some View {
        VStack(alignment: .leading, spacing: ArtisanSpacing.l) {
            CollapsibleSection(title: "Events") {
                eventsList(analysis)
            }
            CollapsibleSection(title: "Phases") {
                phasesView(analysis)
            }
            CollapsibleSection(title: "Statistics") {
                statisticsView(analysis)
            }
        }
    }

    // MARK: - Readouts

    /// Index into the series and a caption describing what the readouts show.
    private func readoutPoint(_ analysis: RoastAnalysis) -> (index: Int, caption: String)? {
        let times = analysis.series.timeS
        guard !times.isEmpty else { return nil }
        if let t = selectedTime, let i = RoastDetailSupport.nearestIndex(times, to: t) {
            return (i, "At \(Format.duration(times[i]))")
        }
        if let drop = analysis.events.first(where: { $0.kind == .drop }), Int(drop.index) < times.count {
            return (Int(drop.index), "At drop")
        }
        return (times.count - 1, "At end")
    }

    private func readoutStrip(_ analysis: RoastAnalysis) -> some View {
        let unit = analysis.unit
        let point = readoutPoint(analysis)
        let series = analysis.series
        let index = point?.index ?? -1
        let bt = RoastDetailSupport.value(series.bt, index)
        let et = RoastDetailSupport.value(series.et, index)
        let ror = RoastDetailSupport.value(series.rorBt, index)
        let time = RoastDetailSupport.value(series.timeS, index)

        return VStack(alignment: .leading, spacing: ArtisanSpacing.s) {
            HStack(spacing: ArtisanSpacing.s) {
                Text(point?.caption ?? "No data")
                    .font(ArtisanFont.label)
                    .foregroundStyle(ArtisanColor.secondaryText)
                if selectedTime != nil {
                    Button("Reset") { selectedTime = nil }
                        .buttonStyle(.plain)
                        .font(ArtisanFont.label)
                        .foregroundStyle(ArtisanColor.secondaryText)
                }
            }

            LazyVGrid(
                columns: [GridItem(.adaptive(minimum: 120), spacing: ArtisanSpacing.m, alignment: .leading)],
                alignment: .leading,
                spacing: ArtisanSpacing.m
            ) {
                ReadoutView(label: "BT", value: Format.temperature(bt), unit: unit.symbol, color: ArtisanColor.bt)
                ReadoutView(label: "ET", value: Format.temperature(et), unit: unit.symbol, color: ArtisanColor.et)
                ReadoutView(label: "ΔBT", value: Format.ror(ror), unit: "°/min", color: ArtisanColor.btRoR)
                ReadoutView(label: "Time", value: Format.duration(time))
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
    }

    // MARK: - Events

    @ViewBuilder
    private func eventsList(_ analysis: RoastAnalysis) -> some View {
        let events = analysis.events.sorted { $0.timeS < $1.timeS }
        if events.isEmpty {
            Text("No events marked")
                .font(ArtisanFont.body)
                .foregroundStyle(ArtisanColor.secondaryText)
        } else {
            VStack(alignment: .leading, spacing: ArtisanSpacing.s) {
                ForEach(events) { event in
                    Button {
                        selectedTime = event.timeS
                    } label: {
                        eventRow(event, unit: analysis.unit)
                    }
                    .buttonStyle(.plain)
                    .accessibilityElement(children: .combine)
                    .accessibilityHint("Moves the cursor to this event")
                }
            }
        }
    }

    private func eventRow(_ event: RoastEventMark, unit: TempUnit) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: ArtisanSpacing.s) {
            Text(event.label)
                .font(ArtisanFont.label)
                .foregroundStyle(ArtisanColor.secondaryText)
                .frame(minWidth: 96, alignment: .leading)
            Text(Format.duration(event.timeS))
                .font(ArtisanFont.body)
                .monospacedDigit()
            Spacer(minLength: ArtisanSpacing.s)
            Text("BT \(RoastDetailSupport.temperature(event.bt, unit))")
                .font(ArtisanFont.body)
                .monospacedDigit()
        }
        .padding(.vertical, 4)
        .contentShape(Rectangle())
    }

    // MARK: - Phases

    @ViewBuilder
    private func phasesView(_ analysis: RoastAnalysis) -> some View {
        if analysis.phases.isEmpty {
            Text("Phases need CHARGE, DRY END and FC START.")
                .font(ArtisanFont.body)
                .foregroundStyle(ArtisanColor.secondaryText)
        } else {
            VStack(alignment: .leading, spacing: ArtisanSpacing.m) {
                PhaseBar(phases: analysis.phases)
                Grid(alignment: .leading, horizontalSpacing: ArtisanSpacing.m, verticalSpacing: ArtisanSpacing.s) {
                    GridRow {
                        phaseCell("Phase", label: true)
                        phaseCell("Time", label: true)
                        phaseCell("Share", label: true)
                        phaseCell("ΔT", label: true)
                        phaseCell("RoR", label: true)
                    }
                    ForEach(analysis.phases) { phase in
                        GridRow {
                            phaseCell(phase.name)
                            phaseCell(Format.duration(phase.durationS))
                            phaseCell(Format.percent(phase.percent))
                            phaseCell(RoastDetailSupport.temperature(phase.tempRise, analysis.unit))
                            phaseCell(RoastDetailSupport.ror(phase.meanRor))
                        }
                    }
                }
            }
        }
    }

    private func phaseCell(_ text: String, label: Bool = false) -> some View {
        Text(text)
            .font(label ? ArtisanFont.label : ArtisanFont.body)
            .foregroundStyle(label ? ArtisanColor.secondaryText : ArtisanColor.text)
            .monospacedDigit()
    }

    // MARK: - Statistics

    @ViewBuilder
    private func statisticsView(_ analysis: RoastAnalysis) -> some View {
        let s = analysis.statistics
        let unit = analysis.unit
        VStack(alignment: .leading, spacing: ArtisanSpacing.s) {
            KeyValueRow("Total time", Format.duration(s.totalTimeS))
            KeyValueRow("Charge BT", RoastDetailSupport.temperature(s.chargeBt, unit))
            KeyValueRow("Charge ET", RoastDetailSupport.temperature(s.chargeEt, unit))
            KeyValueRow(
                "Turning point",
                "\(Format.duration(s.turningPointTimeS)) at \(RoastDetailSupport.temperature(s.turningPointBt, unit))"
            )
            KeyValueRow("Dry end", Format.duration(s.dryEndTimeS))
            KeyValueRow("FC start", Format.duration(s.fcStartTimeS))
            KeyValueRow(
                "Drop",
                "\(Format.duration(s.dropTimeS)) at \(RoastDetailSupport.temperature(s.dropBt, unit))"
            )
            KeyValueRow("DTR", Format.percent(s.dtrPercent))
            KeyValueRow("Mean RoR", RoastDetailSupport.ror(s.meanRorBt))
            KeyValueRow("AUC", RoastDetailSupport.degreeMinutes(s.auc))
            KeyValueRow("Weight in", Format.grams(summary?.weightInG ?? .nan))
            KeyValueRow("Weight out", Format.grams(summary?.weightOutG ?? .nan))
            KeyValueRow("Weight loss", Format.percent(s.weightLossPercent))
            KeyValueRow("Roaster", RoastDetailSupport.text(summary?.roaster))
            KeyValueRow("Beans", RoastDetailSupport.text(summary?.beans))
            KeyValueRow("Samples", summary.map { "\($0.sampleCount)" } ?? "—")
        }
    }
}

// MARK: - Private state types

/// Identifies one analysis: re-run when the roast or any analysis setting changes.
private struct AnalysisKey: Equatable {
    let recordID: UUID
    let settings: AnalysisSettings
}

/// The parsed profile of the record currently shown.
private struct LoadedProfile {
    let recordID: UUID
    let profile: RoastProfile
}
