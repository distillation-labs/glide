//! Failure classification for cloud completion calls. Errors carry an HTTP status at most, never request or response text.

/// Failure classes reported by the cloud tier.
public enum CloudErrorClass: Sendable, Equatable {
    /// Missing or rejected API key (HTTP 401 or 403).
    case auth
    /// Provider rate limit (HTTP 429).
    case rateLimit
    /// Transport failure, including the 2 s deadline.
    case network
    /// Any other failure, including content errors (4xx), 5xx, and malformed responses.
    case other
}

/// A classified cloud failure. Its description is fixed and never includes prompt or completion text.
public struct CloudError: Error, Equatable, Sendable, CustomStringConvertible {
    public let errorClass: CloudErrorClass
    public let httpStatus: Int?

    public init(_ errorClass: CloudErrorClass, httpStatus: Int? = nil) {
        self.errorClass = errorClass
        self.httpStatus = httpStatus
    }

    /// True for auth failures and 5xx server errors. Only these fall back to the next provider.
    public var permitsFallback: Bool {
        if errorClass == .auth {
            return true
        }
        if let httpStatus, (500...599).contains(httpStatus) {
            return true
        }
        return false
    }

    public var description: String {
        if let httpStatus {
            return "CloudError(\(errorClass), status: \(httpStatus))"
        }
        return "CloudError(\(errorClass))"
    }

    static func classify(httpStatus status: Int) -> CloudError {
        switch status {
        case 401, 403:
            return CloudError(.auth, httpStatus: status)
        case 429:
            return CloudError(.rateLimit, httpStatus: status)
        default:
            return CloudError(.other, httpStatus: status)
        }
    }
}
