// PUBLIC API CONTRACT: the roast detail screen. The owner implements the body.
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

    public var body: some View {
        Text(record.title) // placeholder
    }
}
