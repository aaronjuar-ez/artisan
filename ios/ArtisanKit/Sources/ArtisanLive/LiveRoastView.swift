// PUBLIC API CONTRACT: the live logging screen. The owner implements it.
import SwiftUI
import ArtisanCore
import ArtisanDesign
import ArtisanChart
import ArtisanLibrary

/// Live logging: pick a source (simulator or a BLE device), start/stop, mark
/// events, see readouts and the growing chart, save to the library.
/// Reads `SettingsStore` from the environment.
public struct LiveRoastView: View {
    public init(library: RoastLibrary) {
        self.library = library
    }
    let library: RoastLibrary

    public var body: some View {
        Text("Live") // placeholder
    }
}
