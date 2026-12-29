import Foundation
import CoreImage
import ImageIO
import UniformTypeIdentifiers

@main struct ContractTests {
    static func main() throws {
        let token = String(repeating: "a", count: 64)
        let request = "GET /frame HTTP/1.1\r\nHost: minik-camera.local:9841\r\nAuthorization: Bearer \(token)\r\nConnection: close\r\n\r\n"
        precondition(CameraContract.authorized(Data(request.utf8), token: token))
        for altered in [
            request.replacingOccurrences(of: token, with: String(repeating: "b", count: 64)),
            request.replacingOccurrences(of: "/frame", with: "/frame?token=\(token)"),
            request.replacingOccurrences(of: "GET ", with: "POST "),
            request.replacingOccurrences(of: "Connection: close", with: "Content-Length: 1"),
            request.replacingOccurrences(of: "Connection: close", with: "Authorization: Bearer \(token)"),
            request + "unrequested body",
            String(repeating: "a", count: CameraContract.headerLimit + 1)
        ] {
            precondition(!CameraContract.authorized(Data(altered.utf8), token: token))
        }
        let synthetic = CameraFrame(jpeg: Data([0xff, 0xd8, 0xff, 0xd9]), sequence: 1, timestamp: 100)
        precondition(synthetic.response(now: 101).starts(with: Data("HTTP/1.1 200 OK".utf8)))
        for time in [99.0, 102.0, 200.0] {
            precondition(synthetic.response(now: time).starts(with: Data("HTTP/1.1 503".utf8)))
        }
        let oversized = CameraFrame(jpeg: Data(repeating: 0, count: CameraContract.jpegLimit + 1),
            sequence: 2, timestamp: 100)
        precondition(oversized.response(now: 100).starts(with: Data("HTTP/1.1 503".utf8)))
        if CommandLine.arguments.count == 2 {
            let bounds = CGRect(x: 0, y: 0, width: 320, height: 240)
            let image = CIImage(color: CIColor(red: 0.85, green: 0.25, blue: 0.1))
                .cropped(to: bounds)
            let raster = CIContext(options: [.useSoftwareRenderer: true])
                .createCGImage(image, from: bounds)!
            let bytes = NSMutableData()
            let destination = CGImageDestinationCreateWithData(bytes, UTType.jpeg.identifier as CFString, 1, nil)!
            CGImageDestinationAddImage(destination, raster,
                [kCGImageDestinationLossyCompressionQuality: 0.75] as CFDictionary)
            precondition(CGImageDestinationFinalize(destination))
            precondition(bytes.length <= CameraContract.jpegLimit)
            try (bytes as Data).write(to: URL(fileURLWithPath: CommandLine.arguments[1]), options: .withoutOverwriting)
        }
        print("PASS HOST synthetic authorization/bounds/freshness. No capture, permission request, or listener.")
    }
}
