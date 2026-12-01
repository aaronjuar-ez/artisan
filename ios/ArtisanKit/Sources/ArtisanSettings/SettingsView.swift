// PUBLIC API CONTRACT: the settings screen. The owner implements it.
import SwiftUI
import ArtisanCore
import ArtisanDesign

/// Units, smoothing, RoR window, sampling interval, about (core version).
/// Reads `SettingsStore` from the environment.
public struct SettingsView: View {
    public init() {}
    public var body: some View {
        Text("Settings") // placeholder
    }
}
