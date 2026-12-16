import SwiftUI
import ArtisanCore
import ArtisanDesign
import ArtisanLibrary
import ArtisanDetail
import ArtisanLive
import ArtisanSettings

@main
struct ArtisanApp: App {
    @State private var settings = SettingsStore()
    @State private var library = RoastLibrary()

    var body: some Scene {
        WindowGroup {
            RootView(library: library)
                .environment(settings)
                .task { try? library.load() }
        }
    }
}

struct RootView: View {
    let library: RoastLibrary
    @State private var tab: Tab = .roasts
    @State private var importError: String?

    enum Tab: Hashable { case roasts, live, settings }

    var body: some View {
        TabView(selection: $tab) {
            NavigationStack {
                RoastListView(library: library) { record in
                    RoastDetailView(record: record, library: library)
                }
            }
            .tabItem { Label("Roasts", systemImage: "list.bullet") }
            .tag(Tab.roasts)

            NavigationStack { LiveRoastView(library: library) }
                .tabItem { Label("Live", systemImage: "waveform.path.ecg") }
                .tag(Tab.live)

            NavigationStack { SettingsView() }
                .tabItem { Label("Settings", systemImage: "slider.horizontal.3") }
                .tag(Tab.settings)
        }
        .tint(ArtisanColor.text)
        // Files opened with "Open in Artisan" / the share sheet / AirDrop.
        .onOpenURL { url in
            do {
                try library.importFile(at: url)
                tab = .roasts
            } catch {
                importError = error.localizedDescription
            }
        }
        .alert("Could not import", isPresented: Binding(get: { importError != nil }, set: { if !$0 { importError = nil } })) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(importError ?? "")
        }
    }
}
