// Preview gallery of every ArtisanDesign component. Shown in light and dark in #Preview.
import SwiftUI

/// Preview gallery of all ArtisanDesign components, for design review and previews.
public struct DesignGallery: View {
    /// Creates the gallery.
    public init() {}

    @State private var sampleText = ""

    /// One named color in the palette swatch list.
    private struct Swatch: Identifiable {
        let name: String
        let color: Color
        var id: String { name }
    }

    private var swatches: [Swatch] {
        [
            Swatch(name: "Canvas", color: ArtisanColor.canvas),
            Swatch(name: "Panel", color: ArtisanColor.panel),
            Swatch(name: "Text", color: ArtisanColor.text),
            Swatch(name: "Secondary text", color: ArtisanColor.secondaryText),
            Swatch(name: "Hairline", color: ArtisanColor.hairline),
            Swatch(name: "ET", color: ArtisanColor.et),
            Swatch(name: "ET RoR", color: ArtisanColor.etRoR),
            Swatch(name: "BT", color: ArtisanColor.bt),
            Swatch(name: "BT RoR", color: ArtisanColor.btRoR),
        ]
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: ArtisanSpacing.l) {
                SectionHeader("Colors")
                VStack(alignment: .leading, spacing: ArtisanSpacing.s) {
                    ForEach(swatches) { swatch in
                        HStack(spacing: ArtisanSpacing.s) {
                            Rectangle()
                                .fill(swatch.color)
                                .frame(width: 40, height: 24)
                                .hairlineBorder()
                            Text(swatch.name)
                                .font(ArtisanFont.body)
                            Spacer()
                        }
                    }
                }

                SectionHeader("Type")
                VStack(alignment: .leading, spacing: ArtisanSpacing.s) {
                    Text("Body 13 pt, sentence case")
                        .font(ArtisanFont.body)
                    Text("203.4")
                        .font(ArtisanFont.readout)
                    Text("Label 10 pt, grey")
                        .font(ArtisanFont.label)
                        .foregroundStyle(ArtisanColor.secondaryText)
                    EventMarkerView("First crack")
                        .frame(height: 48)
                }

                SectionHeader("Readouts")
                VStack(alignment: .leading, spacing: ArtisanSpacing.m) {
                    ReadoutView(label: "ET", value: "203.4", unit: "°C", color: ArtisanColor.et)
                    ReadoutView(label: "BT", value: "151.2", unit: "°C", color: ArtisanColor.bt)
                    ReadoutView(label: "RoR", value: "8.7", unit: "°C/min", color: ArtisanColor.etRoR)
                    ReadoutView(label: "Elapsed", value: "05:12")
                }

                SectionHeader("Buttons")
                VStack(alignment: .leading, spacing: ArtisanSpacing.s) {
                    Button("Start") {}
                        .buttonStyle(.artisan)
                    Button("Stop") {}
                        .buttonStyle(.artisan(active: true))
                    Button("Disabled") {}
                        .buttonStyle(.artisan)
                        .disabled(true)
                }

                SectionHeader("Statistics")
                VStack(spacing: 0) {
                    KeyValueRow("Charge", "02:14")
                    KeyValueRow("Development", "18.2 %")
                    KeyValueRow("Weight loss", "14.6 %")
                }

                SectionHeader("Input")
                TextField("Roast name", text: $sampleText)
                    .textFieldStyle(.artisan)

                SectionHeader("Panel and border")
                VStack(alignment: .leading, spacing: ArtisanSpacing.s) {
                    Text("A panel with a hairline border")
                        .font(ArtisanFont.body)
                }
                .padding(ArtisanSpacing.m)
                .frame(maxWidth: .infinity, alignment: .leading)
                .artisanPanel()
                HStack(alignment: .top, spacing: ArtisanSpacing.m) {
                    VStack {
                        Text("Horizontal").font(ArtisanFont.label)
                        Hairline()
                    }
                    Hairline(.vertical)
                        .frame(height: 24)
                }

                SectionHeader("Empty state")
                EmptyStateView(title: "No roasts yet", message: "Start a roast to see it here.")
                    .frame(height: 120)
                    .hairlineBorder()
            }
            .padding(ArtisanSpacing.m)
        }
        .artisanScreen()
    }
}

#Preview("Design gallery, light") {
    DesignGallery()
        .preferredColorScheme(.light)
}

#Preview("Design gallery, dark") {
    DesignGallery()
        .preferredColorScheme(.dark)
}
