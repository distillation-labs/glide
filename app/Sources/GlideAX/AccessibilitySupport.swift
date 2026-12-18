//! Low-level Accessibility access shared by the reader, inserter, and inspector.
//! Callers must run the secure-field checks before reading any field value.

import AppKit
import ApplicationServices

enum AccessibilitySupport {
    static let secureSubrole = "AXSecureTextField"
    static let secureRoles: Set<String> = ["AXSecureTextField"]

    /// Asks the frontmost application for its focused element. The system-wide query
    /// fails with kAXErrorCannotComplete on some macOS versions, so it is only a fallback.
    static func focusedElement() -> AXUIElement? {
        if let app = NSWorkspace.shared.frontmostApplication {
            let appElement = AXUIElementCreateApplication(app.processIdentifier)
            if let value = copyAttribute(appElement, kAXFocusedUIElementAttribute),
               CFGetTypeID(value) == AXUIElementGetTypeID() {
                return (value as! AXUIElement)
            }
        }
        let system = AXUIElementCreateSystemWide()
        guard let value = copyAttribute(system, kAXFocusedUIElementAttribute),
              CFGetTypeID(value) == AXUIElementGetTypeID() else {
            return nil
        }
        return (value as! AXUIElement)
    }

    static func isSecure(_ element: AXUIElement) -> Bool {
        if string(element, kAXSubroleAttribute) == secureSubrole {
            return true
        }
        if let role = string(element, kAXRoleAttribute), secureRoles.contains(role) {
            return true
        }
        return false
    }

    static func string(_ element: AXUIElement, _ attribute: String) -> String? {
        guard let value = copyAttribute(element, attribute), CFGetTypeID(value) == CFStringGetTypeID() else {
            return nil
        }
        return value as? String
    }

    static func selectedRange(_ element: AXUIElement) -> CFRange? {
        guard let value = copyAttribute(element, kAXSelectedTextRangeAttribute),
              CFGetTypeID(value) == AXValueGetTypeID() else {
            return nil
        }
        var range = CFRange()
        guard AXValueGetValue(value as! AXValue, .cfRange, &range) else {
            return nil
        }
        return range
    }

    static func stringValue(_ element: AXUIElement) -> String? {
        copyAttribute(element, kAXValueAttribute) as? String
    }

    @discardableResult
    static func setSelectedRange(_ element: AXUIElement, _ range: CFRange) -> Bool {
        var mutable = range
        guard let value = AXValueCreate(.cfRange, &mutable) else {
            return false
        }
        return AXUIElementSetAttributeValue(element, kAXSelectedTextRangeAttribute as CFString, value) == .success
    }

    /// Caret rect in AppKit global coordinates (bottom-left origin), or nil when the app does not report bounds.
    ///
    /// Bounds for a zero-length range are wrong in some apps (TextEdit reports the top line of the field). The
    /// character before the caret gives the correct line and x position, so it is used first. At a line start the
    /// character after the caret is used. The zero-length query is the last resort.
    static func caretRect(_ element: AXUIElement, location: Int) -> CGRect? {
        if location > 0, !isLineBreak(element, at: location - 1), let glyph = characterRect(element, at: location - 1) {
            return appKitRect(CGRect(x: glyph.maxX, y: glyph.minY, width: 0, height: glyph.height))
        }
        if !isLineBreak(element, at: location), let glyph = characterRect(element, at: location) {
            return appKitRect(CGRect(x: glyph.minX, y: glyph.minY, width: 0, height: glyph.height))
        }
        return rangeRect(element, location: location, length: 0).flatMap(appKitRect) ?? textMarkerCaretRect(element)
    }

    /// Caret rect from text markers. Chromium and Electron fields return nothing for range bounds, but their
    /// text-marker bounds track the caret. Only geometry is read here, never the text.
    private static func textMarkerCaretRect(_ element: AXUIElement) -> CGRect? {
        guard let marker = copyAttribute(element, "AXSelectedTextMarkerRange"),
              let value = copyParameterized(element, "AXBoundsForTextMarkerRange", marker),
              CFGetTypeID(value) == AXValueGetTypeID() else {
            return nil
        }
        var rect = CGRect.zero
        guard AXValueGetValue(value as! AXValue, .cgRect, &rect), rect.height > 0 else {
            return nil
        }
        return appKitRect(rect)
    }

    private static func characterRect(_ element: AXUIElement, at location: Int) -> CGRect? {
        rangeRect(element, location: location, length: 1)
    }

    /// Bounds in Quartz global coordinates (top-left origin) for a range, or nil when the app does not report them.
    private static func rangeRect(_ element: AXUIElement, location: Int, length: Int) -> CGRect? {
        var range = CFRange(location: location, length: length)
        guard let rangeValue = AXValueCreate(.cfRange, &range),
              let value = copyParameterized(element, kAXBoundsForRangeParameterizedAttribute, rangeValue),
              CFGetTypeID(value) == AXValueGetTypeID() else {
            return nil
        }
        var rect = CGRect.zero
        guard AXValueGetValue(value as! AXValue, .cgRect, &rect), rect.height > 0 else {
            return nil
        }
        return rect
    }

    /// True for a line break or for text that cannot be read, so the caller falls back to other geometry.
    private static func isLineBreak(_ element: AXUIElement, at location: Int) -> Bool {
        var range = CFRange(location: location, length: 1)
        guard let rangeValue = AXValueCreate(.cfRange, &range),
              let text = copyParameterized(element, kAXStringForRangeParameterizedAttribute, rangeValue) as? String else {
            return true
        }
        return text.isEmpty || text == "\n" || text == "\r"
    }

    private static func appKitRect(_ quartz: CGRect) -> CGRect? {
        guard let primaryHeight = NSScreen.screens.first?.frame.height else {
            return nil
        }
        return CGRect(x: quartz.minX, y: primaryHeight - quartz.maxY, width: quartz.width, height: quartz.height)
    }

    static func copyAttribute(_ element: AXUIElement, _ attribute: String) -> CFTypeRef? {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, attribute as CFString, &value) == .success else {
            return nil
        }
        return value
    }

    private static func copyParameterized(_ element: AXUIElement, _ attribute: String, _ parameter: CFTypeRef) -> CFTypeRef? {
        var value: CFTypeRef?
        guard AXUIElementCopyParameterizedAttributeValue(element, attribute as CFString, parameter, &value) == .success else {
            return nil
        }
        return value
    }
}
