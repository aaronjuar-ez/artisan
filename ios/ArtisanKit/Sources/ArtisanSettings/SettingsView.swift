// PUBLIC API CONTRACT: the settings screen. The owner implements it.
import SwiftUI
import Observation
import Foundation
import ArtisanCore
import ArtisanDesign

/// Units, smoothing, RoR window, sampling interval, about (core version).
/// Reads `SettingsStore` from the environment.
public struct SettingsView: View {
    public init() {}

    @Environment(SettingsStore.self) private var settings
    @State private var confirmingReset = false

    private static let siteURL = URL(string: "https://artisan-scope.org")!

    public var body: some View {
        @Bindable var settings = settings
        ScrollView {
            VStack(alignment: .leading, spacing: ArtisanSpacing.l) {
                unitsSection
                curvesSection(settings: $settings)
                loggingSection(settings: $settings)
                aboutSection
                resetSection
            }
            .padding(.horizontal, ArtisanSpacing.m)
            .padding(.vertical, ArtisanSpacing.m)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(ArtisanColor.canvas.ignoresSafeArea())
        .artisanScreen()
        .navigationTitle("Settings")
        .confirmationDialog(
            "Reset all settings to their defaults?",
            isPresented: $confirmingReset,
            titleVisibility: .visible
        ) {
            Button("Reset to defaults", role: .destructive) {
                settings.resetToDefaults()
            }
            Button("Cancel", role: .cancel) {}
        }
    }

    // MARK: Sections

    private var unitsSection: some View {
        VStack(alignment: .leading, spacing: ArtisanSpacing.s) {
            SectionHeader("Units")
            HStack(spacing: ArtisanSpacing.s) {
                ForEach(TempUnit.allCases) { unit in
                    Button(unit.symbol) {
                        settings.unit = unit
                    }
                    .buttonStyle(.artisan(active: settings.unit == unit))
                    .accessibilityAddTraits(settings.unit == unit ? .isSelected : [])
                }
            }
            .padding(.top, ArtisanSpacing.s)
        }
    }

    private func curvesSection(settings: Bindable<SettingsStore>) -> some View {
        VStack(alignment: .leading, spacing: ArtisanSpacing.s) {
            SectionHeader("Curves")
            Stepper(value: settings.smoothingWindow, in: 1...15) {
                StepperLabel("Smoothing", "\(settings.wrappedValue.smoothingWindow) samples")
            }
            .padding(.vertical, ArtisanSpacing.s)
            Hairline()
            Stepper(value: settings.rorWindowSeconds, in: 5...60, step: 1) {
                StepperLabel("RoR window", "\(Int(settings.wrappedValue.rorWindowSeconds.rounded())) s")
            }
            .padding(.vertical, ArtisanSpacing.s)
            Hairline()
            Stepper(value: settings.rorSmoothingWindow, in: 1...15) {
                StepperLabel("RoR smoothing", "\(settings.wrappedValue.rorSmoothingWindow) samples")
            }
            .padding(.vertical, ArtisanSpacing.s)
            Hairline()
            Toggle("Show RoR", isOn: settings.showRoR)
                .font(ArtisanFont.body)
                .foregroundStyle(ArtisanColor.text)
                .padding(.vertical, ArtisanSpacing.s)
            Hairline()
        }
    }

    private func loggingSection(settings: Bindable<SettingsStore>) -> some View {
        VStack(alignment: .leading, spacing: ArtisanSpacing.s) {
            SectionHeader("Logging")
            Stepper(value: settings.sampleInterval, in: 0.5...5, step: 0.5) {
                StepperLabel("Sample interval", String(format: "%.1f s", settings.wrappedValue.sampleInterval))
            }
            .padding(.vertical, ArtisanSpacing.s)
            Hairline()
        }
    }

    private var aboutSection: some View {
        VStack(alignment: .leading, spacing: ArtisanSpacing.s) {
            SectionHeader("About")
            KeyValueRow("Core version", coreVersion())
                .padding(.vertical, ArtisanSpacing.s)
            KeyValueRow("App version", appVersion)
                .padding(.vertical, ArtisanSpacing.s)
            KeyValueRow("License", "AGPL-3.0")
                .padding(.vertical, ArtisanSpacing.s)
            Link(destination: Self.siteURL) {
                Text("artisan-scope.org")
                    .underline()
                    .font(ArtisanFont.body)
                    .foregroundStyle(ArtisanColor.text)
            }
            .padding(.vertical, ArtisanSpacing.s)
            Hairline()
        }
    }

    private var resetSection: some View {
        Button("Reset to defaults") {
            confirmingReset = true
        }
        .buttonStyle(.artisan)
        .padding(.top, ArtisanSpacing.s)
    }

    private var appVersion: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "—"
    }
}

/// Label left (text color), value right (grey, monospaced digits) for steppers;
/// unlike KeyValueRow it draws no hairline, the section adds one below the whole stepper.
private struct StepperLabel: View {
    let label: String
    let value: String
    init(_ label: String, _ value: String) { self.label = label; self.value = value }
    var body: some View {
        HStack {
            Text(label).foregroundStyle(ArtisanColor.text)
            Spacer()
            Text(value).monospacedDigit().foregroundStyle(ArtisanColor.secondaryText)
        }
        .font(ArtisanFont.body)
    }
}
