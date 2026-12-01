// Placeholder implementation of DesignAPI.swift. To be replaced by the ArtisanDesign owner.
import SwiftUI

enum DesignImpl {
    static var canvas: Color { Color(white: 0.98) }
    static var panel: Color { .white }
    static var text: Color { Color(white: 0.13) }
    static var secondaryText: Color { Color(white: 0.6) }
    static var hairline: Color { Color(white: 0.9) }
    static var et: Color { Color(red: 0xD9 / 255, green: 0x36 / 255, blue: 0x1E / 255) }
    static var bt: Color { Color(red: 0x1F / 255, green: 0x4F / 255, blue: 0xD6 / 255) }
    static var etRoR: Color { et.opacity(0.5) }
    static var btRoR: Color { bt.opacity(0.5) }
    static var body: Font { .system(size: 13) }
    static var readout: Font { .system(size: 28).monospacedDigit() }
    static var label: Font { .system(size: 10) }

    static func hairline(_ axis: Hairline.Axis) -> some View {
        Rectangle().fill(hairline).frame(width: axis == .vertical ? 1 : nil, height: axis == .horizontal ? 1 : nil)
    }
    static func button(configuration: ButtonStyle.Configuration, isActive: Bool) -> some View {
        configuration.label.padding(8).border(text)
    }
    static func readout(label: String, value: String, unit: String, color: Color?) -> some View {
        VStack(alignment: .leading) { Text(value).font(readout); Text(label).font(self.label) }
    }
    static func sectionHeader(_ title: String) -> some View { Text(title) }
    static func keyValueRow(_ label: String, _ value: String) -> some View {
        HStack { Text(label); Spacer(); Text(value) }
    }
    static func screen<V: View>(_ v: V) -> some View { v.background(canvas) }
    static func panel<V: View>(_ v: V) -> some View { v.background(panel) }
    static func hairlineBorder<V: View>(_ v: V) -> some View { v.border(hairline) }
}
