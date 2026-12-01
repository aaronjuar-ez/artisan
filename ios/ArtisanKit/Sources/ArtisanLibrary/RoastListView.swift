// The roast list screen. Public names follow the ArtisanLibrary API contract.
import SwiftUI
import UniformTypeIdentifiers
import ArtisanCore
import ArtisanDesign

/// List of roasts with import (Files app picker, drag and drop), delete, rename,
/// export and search. Navigation to a roast's detail is supplied by the app via `detail`.
///
/// Must be placed inside a `NavigationStack`, which provides the navigation
/// destination for `RoastRecord` values.
public struct RoastListView<Detail: View>: View {
    public init(library: RoastLibrary, @ViewBuilder detail: @escaping (RoastRecord) -> Detail) {
        self.library = library
        self.detail = detail
    }
    let library: RoastLibrary
    let detail: (RoastRecord) -> Detail

    @State private var searchText = ""
    @State private var showImporter = false
    @State private var errorMessage: String?
    @State private var renameTarget: RoastRecord?
    @State private var renameText = ""
    @State private var exportItem: ExportItem?

    public var body: some View {
        List {
            ForEach(filteredRecords) { record in
                NavigationLink(value: record) {
                    RoastRow(record: record)
                }
                .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                    Button(role: .destructive) {
                        delete([record])
                    } label: {
                        Label("Delete", systemImage: "trash")
                    }
                    Button {
                        beginRename(record)
                    } label: {
                        Label("Rename", systemImage: "pencil")
                    }
                    .tint(ArtisanColor.secondaryText)
                }
                .contextMenu {
                    rowMenu(for: record)
                }
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .listRowSeparatorTint(ArtisanColor.hairline)
        // Own alert on the list: two alerts chained on one view can hide each other.
        .alert("Rename roast", isPresented: renamePresented) {
            TextField("Title", text: $renameText)
            Button("Cancel", role: .cancel) { renameTarget = nil }
            Button("Save") { commitRename() }
        } message: {
            Text("Enter a new title.")
        }
        .artisanScreen()
        .overlay { overlayContent }
        .searchable(text: $searchText, prompt: "Search roasts")
        .navigationTitle("Roasts")
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button("Import") { showImporter = true }
                    .buttonStyle(.artisan)
            }
        }
        .fileImporter(isPresented: $showImporter,
                      allowedContentTypes: UTType.artisanImportable,
                      allowsMultipleSelection: true) { result in
            handleImport(result)
        }
        .dropDestination(for: URL.self) { urls, _ in
            importAll(urls)
            return true
        }
        .navigationDestination(for: RoastRecord.self) { record in
            detail(record)
        }
        .alert("Could not complete", isPresented: errorPresented) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(errorMessage ?? "")
        }
        .sheet(item: $exportItem) { item in
            ExportSheet(url: item.url)
        }
    }

    // MARK: - Derived state

    /// Records matching the search text in title or beans.
    private var filteredRecords: [RoastRecord] {
        let query = searchText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !query.isEmpty else { return library.records }
        return library.records.filter {
            $0.title.localizedStandardContains(query) || $0.beans.localizedStandardContains(query)
        }
    }

    @ViewBuilder
    private var overlayContent: some View {
        if library.records.isEmpty {
            VStack(spacing: ArtisanSpacing.s) {
                Text("No roasts yet")
                    .font(ArtisanFont.body)
                    .foregroundStyle(ArtisanColor.secondaryText)
                Text("Import .alog, .json or .csv files, or record one in Live.")
                    .font(ArtisanFont.body)
                    .foregroundStyle(ArtisanColor.secondaryText)
                    .multilineTextAlignment(.center)
            }
            .padding(ArtisanSpacing.m)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if filteredRecords.isEmpty {
            Text("No matching roasts")
                .font(ArtisanFont.body)
                .foregroundStyle(ArtisanColor.secondaryText)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private var errorPresented: Binding<Bool> {
        Binding(get: { errorMessage != nil }, set: { if !$0 { errorMessage = nil } })
    }

    private var renamePresented: Binding<Bool> {
        Binding(get: { renameTarget != nil }, set: { if !$0 { renameTarget = nil } })
    }

    // MARK: - Context menu

    @ViewBuilder
    private func rowMenu(for record: RoastRecord) -> some View {
        // Export on tap (not while building the menu) and share from the export sheet.
        Button {
            exportForSharing(record, format: .alog)
        } label: {
            Label("Share", systemImage: "square.and.arrow.up")
        }
        Button {
            exportForSharing(record, format: .json)
        } label: {
            Label("Export as JSON", systemImage: "curlybraces")
        }
        Button {
            exportForSharing(record, format: .csv)
        } label: {
            Label("Export as CSV", systemImage: "tablecells")
        }
        Divider()
        Button {
            beginRename(record)
        } label: {
            Label("Rename", systemImage: "pencil")
        }
        Button(role: .destructive) {
            delete([record])
        } label: {
            Label("Delete", systemImage: "trash")
        }
    }

    // MARK: - Actions

    private func handleImport(_ result: Result<[URL], Error>) {
        switch result {
        case .success(let urls):
            importAll(urls)
        case .failure(let error):
            errorMessage = error.localizedDescription
        }
    }

    /// Imports each URL; failures are collected and shown together in one alert.
    private func importAll(_ urls: [URL]) {
        var failures: [String] = []
        for url in urls {
            do {
                try library.importFile(at: url)
            } catch {
                failures.append(error.localizedDescription)
            }
        }
        if !failures.isEmpty {
            errorMessage = failures.joined(separator: "\n")
        }
    }

    private func delete(_ records: [RoastRecord]) {
        do {
            try library.delete(records)
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private func beginRename(_ record: RoastRecord) {
        renameText = record.title
        renameTarget = record
    }

    private func commitRename() {
        guard let target = renameTarget else { return }
        renameTarget = nil
        do {
            try library.rename(target, to: renameText)
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private func exportForSharing(_ record: RoastRecord, format: FileFormat) {
        do {
            exportItem = ExportItem(url: try library.exportFile(for: record, format: format))
        } catch {
            errorMessage = error.localizedDescription
        }
    }
}

// MARK: - Row

/// One roast: title in body text, then a grey line with date, duration and beans.
private struct RoastRow: View {
    let record: RoastRecord

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(record.title)
                .font(ArtisanFont.body)
                .foregroundStyle(ArtisanColor.text)
            Text(details)
                .font(ArtisanFont.body)
                .foregroundStyle(ArtisanColor.secondaryText)
        }
        .padding(.vertical, ArtisanSpacing.s)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }

    private var details: String {
        var parts = [record.roastDate.formatted(date: .abbreviated, time: .shortened)]
        if !record.durationSeconds.isMissing {
            parts.append(Format.duration(record.durationSeconds))
        }
        let beans = record.beans.trimmingCharacters(in: .whitespacesAndNewlines)
        if !beans.isEmpty {
            parts.append(beans)
        }
        return parts.joined(separator: " · ")
    }
}

// MARK: - Export sheet

/// A temporary export file with a share button; presented after JSON/CSV export.
fileprivate struct ExportItem: Identifiable {
    let id = UUID()
    let url: URL
}

private struct ExportSheet: View {
    let url: URL
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            VStack(spacing: ArtisanSpacing.m) {
                Text(url.lastPathComponent)
                    .font(ArtisanFont.body)
                    .foregroundStyle(ArtisanColor.text)
                ShareLink(item: url) {
                    Label("Share or save", systemImage: "square.and.arrow.up")
                }
                .buttonStyle(.artisan)
            }
            .padding(ArtisanSpacing.m)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .artisanScreen()
            .navigationTitle("Export")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }
}
