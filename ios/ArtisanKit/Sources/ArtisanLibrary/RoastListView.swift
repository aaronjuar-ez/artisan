// PUBLIC API CONTRACT: the roast list screen. The owner implements the body.
import SwiftUI
import ArtisanCore
import ArtisanDesign

/// List of roasts with import (Files app picker), delete, rename and search.
/// Navigation to a roast's detail is supplied by the app via `detail`.
public struct RoastListView<Detail: View>: View {
    public init(library: RoastLibrary, @ViewBuilder detail: @escaping (RoastRecord) -> Detail) {
        self.library = library
        self.detail = detail
    }
    let library: RoastLibrary
    let detail: (RoastRecord) -> Detail

    public var body: some View {
        Text("Roasts") // placeholder
    }
}
