import Foundation
import Security

enum CameraContract {
    static let width = 320
    static let height = 240
    static let jpegLimit = 192 * 1024
    static let headerLimit = 2048
    static let freshSeconds: TimeInterval = 2
    static let port: UInt16 = 9841

    static func pairingToken() throws -> String {
        var bytes = [UInt8](repeating: 0, count: 32)
        let result = SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes)
        guard result == errSecSuccess else {
            throw CompanionError.message("Secure random generator failed (\(result)). Camera remains off.")
        }
        return bytes.map { String(format: "%02x", $0) }.joined()
    }

    // HTTPS only. No cookies, query credentials, uploads, redirects or keepalive.
    static func authorized(_ request: Data, token: String) -> Bool {
        guard request.count <= headerLimit, token.utf8.count == 64,
              request.suffix(4) == Data("\r\n\r\n".utf8),
              let text = String(data: request.dropLast(4), encoding: .ascii) else { return false }
        let lines = text.components(separatedBy: "\r\n")
        guard lines.first == "GET /frame HTTP/1.1" else { return false }
        var auth: String?
        var host = false
        for line in lines.dropFirst() {
            guard let separator = line.range(of: ": ") else { return false }
            let key = String(line[..<separator.lowerBound]).lowercased()
            let value = String(line[separator.upperBound...])
            switch key {
            case "authorization":
                guard auth == nil else { return false }
                auth = value
            case "host":
                guard !host, !value.isEmpty else { return false }
                host = true
            case "connection":
                guard value.lowercased() == "close" else { return false }
            default:
                return false
            }
        }
        guard host, let auth else { return false }
        let expected = Array("Bearer \(token)".utf8)
        let supplied = Array(auth.utf8)
        guard supplied.count == expected.count else { return false }
        var difference: UInt8 = 0
        for i in expected.indices { difference |= expected[i] ^ supplied[i] }
        return difference == 0
    }

    static func response(status: String, jpeg: Data = Data(), sequence: UInt64 = 0,
                         ageMS: UInt64 = 0) -> Data {
        var head = "HTTP/1.1 \(status)\r\nContent-Length: \(jpeg.count)\r\n"
        if status == "200 OK" {
            head += "Content-Type: image/jpeg\r\nX-Minik-Frame: \(sequence)\r\nX-Minik-Age-Ms: \(ageMS)\r\n"
        }
        head += "Connection: close\r\nCache-Control: no-store\r\n\r\n"
        var result = Data(head.utf8)
        result.append(jpeg)
        return result
    }
}

enum CompanionError: Error, LocalizedError {
    case message(String)
    var errorDescription: String? {
        switch self { case .message(let text): return text }
    }
}

struct CameraFrame {
    let jpeg: Data
    let sequence: UInt64
    let timestamp: TimeInterval
    func response(now: TimeInterval) -> Data {
        guard sequence > 0, jpeg.count <= CameraContract.jpegLimit,
              now >= timestamp, now - timestamp < CameraContract.freshSeconds else {
            return CameraContract.response(status: "503 Service Unavailable")
        }
        return CameraContract.response(status: "200 OK", jpeg: jpeg, sequence: sequence,
            ageMS: UInt64((now - timestamp) * 1000))
    }
}
