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

    @discardableResult
    static func setSelectedRange(_ element: AXUIElement, _ range: CFRange) -> Bool {
        var mutable = range
        guard let value = AXValueCreate(.cfRange, &mutable) else {
            return false
        }
        return AXUIElementSetAttributeValue(element, kAXSelectedTextRangeAttribute as CFString, value) == .success
    }

    /// Caret rect in AppKit global coordinates (bottom-left origin), or nil when the app does not report bounds.
    static func caretRect(_ element: AXUIElement, location: Int) -> CGRect? {
        var range = CFRange(location: location, length: 0)
        guard let rangeValue = AXValueCreate(.cfRange, &range),
              let value = copyParameterized(element, kAXBoundsForRangeParameterizedAttribute, rangeValue),
              CFGetTypeID(value) == AXValueGetTypeID() else {
            return nil
        }
        var quartz = CGRect.zero
        guard AXValueGetValue(value as! AXValue, .cgRect, &quartz), quartz.height > 0 else {
            return nil
        }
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
