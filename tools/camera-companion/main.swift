import AppKit
import AVFoundation
import CoreImage
import ImageIO
import Network
import Security
import UniformTypeIdentifiers

// All session, network and frame state is owned by this one serial queue.
final class CameraService: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate {
    let queue = DispatchQueue(label: "minik.camera", qos: .userInitiated)
    var report: ((String) -> Void)?
    private var session: AVCaptureSession?
    private var listener: NWListener?
    private var connection: NWConnection?
    private var frame: CameraFrame?
    private var sequence: UInt64 = 0
    private var lastEncode: TimeInterval = 0
    private var token = ""
    private let context = CIContext(options: [.cacheIntermediates: false])
    private var observer: NSObjectProtocol?
    private var running = false

    private func status(_ text: String) {
        DispatchQueue.main.async { self.report?(text) }
    }

    func start(deviceID: String?, identity: SecIdentity, token: String) {
        queue.async { [self] in
            self.stopOnQueue()
            do {
                let device: AVCaptureDevice
                if let deviceID {
                    guard let selected = AVCaptureDevice(uniqueID: deviceID) else {
                        throw CompanionError.message("Selected camera disconnected. Stop, choose camera and Start again.")
                    }
                    device = selected
                } else {
                    guard let builtIn = AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: .unspecified) else {
                        throw CompanionError.message("No built-in camera. Stop and explicitly select an available camera.")
                    }
                    device = builtIn
                }
                let session = AVCaptureSession()
                session.beginConfiguration()
                defer { session.commitConfiguration() }
                guard session.canSetSessionPreset(.vga640x480) else {
                    throw CompanionError.message("Camera cannot supply the bounded VGA preset. Camera off.")
                }
                session.sessionPreset = .vga640x480
                let input = try AVCaptureDeviceInput(device: device)
                guard session.canAddInput(input) else {
                    throw CompanionError.message("Camera input unavailable/in use. Camera off.")
                }
                session.addInput(input)
                let output = AVCaptureVideoDataOutput()
                output.alwaysDiscardsLateVideoFrames = true
                output.videoSettings = [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA]
                output.setSampleBufferDelegate(self, queue: self.queue)
                guard session.canAddOutput(output) else {
                    throw CompanionError.message("Camera output unsupported. Camera off.")
                }
                session.addOutput(output)

                let tls = NWProtocolTLS.Options()
                guard let networkIdentity = sec_identity_create(identity) else {
                    throw CompanionError.message("Cannot use TLS identity. Camera off.")
                }
                sec_protocol_options_set_local_identity(tls.securityProtocolOptions, networkIdentity)
                sec_protocol_options_set_min_tls_protocol_version(tls.securityProtocolOptions, .TLSv12)
                sec_protocol_options_add_tls_application_protocol(tls.securityProtocolOptions, "http/1.1")
                let parameters = NWParameters(tls: tls, tcp: NWProtocolTCP.Options())
                // Never .any, never 0.0.0.0, never advertise Bonjour.
                parameters.requiredLocalEndpoint = .hostPort(host: .ipv4(.loopback),
                    port: NWEndpoint.Port(rawValue: CameraContract.port)!)
                parameters.allowLocalEndpointReuse = false
                let listener = try NWListener(using: parameters)
                self.token = token
                self.session = session
                self.listener = listener
                listener.newConnectionHandler = { [weak self] connection in self?.accept(connection) }
                listener.stateUpdateHandler = { [weak self, weak listener] state in
                    guard let self, let listener, self.listener === listener else { return }
                    switch state {
                    case .ready:
                        self.running = true
                        session.startRunning()
                        if !session.isRunning {
                            self.stopOnQueue()
                            self.status("Camera failed to start. Sharing off.")
                        } else {
                            self.status("SHARING \(device.localizedName). TLS loopback :9841. Waiting for fresh frames.")
                        }
                    case .failed(let error):
                        self.stopOnQueue()
                        self.status("TLS listener failed: \(error). Camera off.")
                    default: break
                    }
                }
                self.observer = NotificationCenter.default.addObserver(
                    forName: AVCaptureSession.runtimeErrorNotification, object: session, queue: nil
                ) { [weak self] notification in
                    let description = (notification.userInfo?[AVCaptureSessionErrorKey] as? Error)?
                        .localizedDescription ?? "Camera runtime error"
                    self?.queue.async {
                        self?.stopOnQueue()
                        self?.status("\(description). Sharing stopped; Start retries explicitly.")
                    }
                }
                listener.start(queue: self.queue)
            } catch {
                self.stopOnQueue()
                self.status(error.localizedDescription)
            }
        }
    }

    func stop(completion: (() -> Void)? = nil) {
        queue.async {
            self.stopOnQueue()
            self.status("Camera OFF. Sharing stopped; pairing token revoked.")
            if let completion { DispatchQueue.main.async(execute: completion) }
        }
    }
    private func stopOnQueue() {
        running = false
        connection?.cancel()
        connection = nil
        listener?.cancel()
        listener = nil
        if let observer { NotificationCenter.default.removeObserver(observer) }
        observer = nil
        if let session {
            session.stopRunning()
            for output in session.outputs {
                (output as? AVCaptureVideoDataOutput)?.setSampleBufferDelegate(nil, queue: nil)
                session.removeOutput(output)
            }
            for input in session.inputs { session.removeInput(input) }
        }
        session = nil
        frame = nil
        sequence = 0
        lastEncode = 0
        token = ""
    }
    private func accept(_ client: NWConnection) {
        guard running, connection == nil else { client.cancel(); return }
        connection = client
        client.stateUpdateHandler = { [weak self, weak client] state in
            guard let self, let client, self.connection === client else { return }
            switch state {
            case .failed, .cancelled: self.connection = nil
            default: break
            }
        }
        client.start(queue: queue)
        // Includes TLS handshake/slow headers/slow readers; no unbounded client queue.
        queue.asyncAfter(deadline: .now() + 2) { [weak self, weak client] in
            guard let self, let client, self.connection === client else { return }
            client.cancel()
            self.connection = nil
        }
        receive(client, accumulated: Data())
    }
    private func receive(_ client: NWConnection, accumulated: Data) {
        client.receive(minimumIncompleteLength: 1,
                       maximumLength: CameraContract.headerLimit + 1 - accumulated.count) {
            [weak self, weak client] data, _, complete, error in
            guard let self, let client, self.running, self.connection === client else { return }
            var request = accumulated
            if let data { request.append(data) }
            guard error == nil, request.count <= CameraContract.headerLimit else {
                client.cancel(); self.connection = nil; return
            }
            if request.range(of: Data("\r\n\r\n".utf8)) != nil {
                let reply: Data
                if !CameraContract.authorized(request, token: self.token) {
                    reply = CameraContract.response(status: "401 Unauthorized")
                } else if let frame = self.frame {
                    reply = frame.response(now: ProcessInfo.processInfo.systemUptime)
                } else {
                    reply = CameraContract.response(status: "503 Service Unavailable")
                }
                client.send(content: reply, completion: .contentProcessed { [weak self, weak client] _ in
                    guard let self, let client else { return }
                    client.cancel()
                    if self.connection === client { self.connection = nil }
                })
            } else if complete || request.count == CameraContract.headerLimit {
                client.cancel(); self.connection = nil
            } else {
                self.receive(client, accumulated: request)
            }
        }
    }
    func captureOutput(_ output: AVCaptureOutput, didOutput sample: CMSampleBuffer,
                       from connection: AVCaptureConnection) {
        guard running else { return }
        let now = ProcessInfo.processInfo.systemUptime
        guard now - lastEncode >= 0.25, let pixel = CMSampleBufferGetImageBuffer(sample) else { return }
        lastEncode = now
        guard let clock = session?.synchronizationClock,
              let format = CMSampleBufferGetFormatDescription(sample) else {
            frame = nil; status("SHARING camera, but sample clock/format unavailable. Stop releases camera."); return
        }
        let age = CMTimeGetSeconds(CMTimeSubtract(CMClockGetTime(clock),
            CMSampleBufferGetPresentationTimeStamp(sample)))
        guard age.isFinite, age >= 0, age < CameraContract.freshSeconds else {
            frame = nil; status("SHARING camera, but sample is stale/invalid. Capture unavailable; Stop releases camera."); return
        }
        let source = CMVideoFormatDescriptionGetDimensions(format)
        guard source.width > 0, source.height > 0, source.width <= 640, source.height <= 480 else {
            frame = nil; status("SHARING camera, but source exceeds bounded VGA capacity. Stop releases camera."); return
        }
        let image = CIImage(cvPixelBuffer: pixel)
        let bounds = CGRect(x: 0, y: 0, width: CameraContract.width, height: CameraContract.height)
        let scale = min(bounds.width / image.extent.width, bounds.height / image.extent.height)
        let scaled = image.transformed(by: CGAffineTransform(scaleX: scale, y: scale))
        let centered = scaled.transformed(by: CGAffineTransform(
            translationX: (bounds.width - scaled.extent.width) / 2 - scaled.extent.minX,
            y: (bounds.height - scaled.extent.height) / 2 - scaled.extent.minY))
        let background = CIImage(color: CIColor.black).cropped(to: bounds)
        guard let raster = context.createCGImage(centered.composited(over: background), from: bounds) else {
            frame = nil; status("SHARING camera, but frame conversion failed; capture unavailable. Stop releases camera."); return
        }
        let bytes = NSMutableData()
        guard let destination = CGImageDestinationCreateWithData(bytes, UTType.jpeg.identifier as CFString, 1, nil) else {
            frame = nil; status("SHARING camera, but JPEG encoder unavailable. Stop releases camera."); return
        }
        CGImageDestinationAddImage(destination, raster,
            [kCGImageDestinationLossyCompressionQuality: 0.75] as CFDictionary)
        guard CGImageDestinationFinalize(destination), bytes.length <= CameraContract.jpegLimit else {
            frame = nil; status("SHARING camera, but JPEG encoding failed/capacity exceeded. Stop releases camera."); return
        }
        sequence += 1
        frame = CameraFrame(jpeg: bytes as Data, sequence: sequence, timestamp: now - age)
        if sequence == 1 || sequence % 20 == 0 {
            status("SHARING: source \(source.width)x\(source.height); JPEG 320x240, up to 4/s, frame \(sequence). No mic.")
        }
    }
}

final class Companion: NSObject, NSApplicationDelegate, NSWindowDelegate {
    let service = CameraService()
    var window: NSWindow!
    let status = NSTextField(wrappingLabelWithString: "Camera OFF. Choose TLS identity, then Start explicitly. No microphone.")
    let token = NSTextField(string: "")
    let password = NSSecureTextField(string: "")
    let cameras = NSPopUpButton()
    let start = NSButton(title: "Start sharing camera", target: nil, action: nil)
    let stop = NSButton(title: "Stop / revoke pairing", target: nil, action: nil)
    let identityLabel = NSTextField(labelWithString: "No TLS identity selected (.p12/.pfx)")
    var identityURL: URL?
    var devices: [AVCaptureDevice] = []
    var generation: UInt64 = 0
    var closing = false
    func applicationDidFinishLaunching(_ notification: Notification) {
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 660, height: 390),
            styleMask: [.titled, .closable, .miniaturizable], backing: .buffered, defer: false)
        window.title = "Minik Camera Companion"
        window.delegate = self
        window.isReleasedWhenClosed = false
        let identity = NSButton(title: "Choose TLS identity...", target: self, action: #selector(chooseIdentity))
        start.target = self; start.action = #selector(begin)
        stop.target = self; stop.action = #selector(end)
        token.isEditable = false; token.isSelectable = true
        token.placeholderString = "Ephemeral pairing token appears only after Start"
        password.placeholderString = "PKCS#12 password (not saved)"
        cameras.addItem(withTitle: "Built-in camera (devices listed after permission)")
        let stack = NSStackView(views: [
            NSTextField(labelWithString: "Local camera sharing over verified TLS; never audio or cloud."),
            identity, identityLabel, password, cameras, start, stop,
            NSTextField(labelWithString: "Pair only your Minik guest. Token is revoked on Stop/close."),
            token, status
        ])
        stack.orientation = .vertical; stack.alignment = .leading; stack.spacing = 12
        stack.translatesAutoresizingMaskIntoConstraints = false
        window.contentView!.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: window.contentView!.leadingAnchor, constant: 20),
            stack.trailingAnchor.constraint(equalTo: window.contentView!.trailingAnchor, constant: -20),
            stack.topAnchor.constraint(equalTo: window.contentView!.topAnchor, constant: 20),
            token.widthAnchor.constraint(equalTo: stack.widthAnchor),
            status.widthAnchor.constraint(equalTo: stack.widthAnchor),
            password.widthAnchor.constraint(equalTo: stack.widthAnchor)
        ])
        service.report = { [weak self] text in
            self?.status.stringValue = text
            if !text.hasPrefix("SHARING") {
                self?.start.isEnabled = true
                self?.cameras.isEnabled = true
                self?.token.stringValue = ""
            }
        }
        window.center(); window.makeKeyAndOrderFront(nil)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }
    @objc func chooseIdentity() {
        guard start.isEnabled else { status.stringValue = "Stop sharing before changing identity."; return }
        let panel = NSOpenPanel()
        panel.canChooseDirectories = false; panel.allowsMultipleSelection = false
        panel.allowedContentTypes = [.pkcs12]
        if panel.runModal() == .OK, let url = panel.url {
            identityURL = url; identityLabel.stringValue = url.lastPathComponent
        }
    }
    func loadIdentity() throws -> SecIdentity {
        let passphrase = password.stringValue
        password.stringValue = ""
        guard let url = identityURL else { throw CompanionError.message("Choose a TLS server identity first. Camera off.") }
        let handle = try FileHandle(forReadingFrom: url)
        let data: Data
        do {
            data = try handle.read(upToCount: 128 * 1024 + 1) ?? Data()
            try handle.close()
        } catch let readError {
            do { try handle.close() } catch let closeError {
                throw CompanionError.message("TLS identity read/close failed: \(readError.localizedDescription); \(closeError.localizedDescription)")
            }
            throw readError
        }
        guard !data.isEmpty, data.count <= 128 * 1024 else {
            throw CompanionError.message("TLS identity size invalid (128 KiB maximum).")
        }
        var imported: CFArray?
        let result = SecPKCS12Import(data as CFData,
            [kSecImportExportPassphrase as String: passphrase,
             kSecImportToMemoryOnly as String: true] as CFDictionary, &imported)
        guard result == errSecSuccess, let list = imported as? [[String: Any]],
              let item = list.first, let value = item[kSecImportItemIdentity as String],
              CFGetTypeID(value as CFTypeRef) == SecIdentityGetTypeID() else {
            throw CompanionError.message("TLS identity/password rejected (\(result)). Camera off.")
        }
        return value as! SecIdentity
    }
    @objc func begin() {
        guard start.isEnabled else { return }
        do {
            let identity = try loadIdentity()
            let pairing = try CameraContract.pairingToken()
            generation += 1
            let request = generation
            start.isEnabled = false
            cameras.isEnabled = false
            status.stringValue = "Camera permission / start pending. Stop cancels."
            let authorized: (Bool) -> Void = { [weak self] granted in
                DispatchQueue.main.async {
                    guard let self, request == self.generation, !self.closing else { return }
                    guard granted else {
                        self.status.stringValue = "Camera permission denied/restricted. Enable in macOS Privacy & Security > Camera, then Start."
                        self.start.isEnabled = true; self.cameras.isEnabled = true
                        return
                    }
                    if self.devices.isEmpty {
                        let discovery = AVCaptureDevice.DiscoverySession(
                            deviceTypes: [.builtInWideAngleCamera, .external],
                            mediaType: .video, position: .unspecified)
                        self.devices = discovery.devices
                        self.cameras.removeAllItems()
                        self.cameras.addItem(withTitle: "Built-in camera")
                        for device in self.devices { self.cameras.addItem(withTitle: device.localizedName) }
                    }
                    let index = self.cameras.indexOfSelectedItem - 1
                    let selected = self.devices.indices.contains(index) ? self.devices[index].uniqueID : nil
                    self.token.stringValue = pairing
                    self.service.start(deviceID: selected, identity: identity, token: pairing)
                }
            }
            switch AVCaptureDevice.authorizationStatus(for: .video) {
            case .authorized: authorized(true)
            case .notDetermined: AVCaptureDevice.requestAccess(for: .video, completionHandler: authorized)
            default: authorized(false)
            }
        } catch { status.stringValue = error.localizedDescription }
    }
    @objc func end() {
        generation += 1; token.stringValue = ""
        service.stop()
    }
    func windowShouldClose(_ sender: NSWindow) -> Bool {
        NSApplication.shared.terminate(nil)
        return false
    }
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        if closing { return .terminateLater }
        closing = true; generation += 1; token.stringValue = ""
        service.stop { sender.reply(toApplicationShouldTerminate: true) }
        return .terminateLater
    }
}

let app = NSApplication.shared
let delegate = Companion()
app.setActivationPolicy(.regular)
app.delegate = delegate
app.run()
