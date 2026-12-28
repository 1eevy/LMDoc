import AppKit
import Foundation
import WebKit

/// Silent native macOS HTML-to-PDF renderer for LMDoc using WebKit + NSPrintOperation.
/// Usage:
///   lmdoc-html2pdf <input.html> <output.pdf> [width_mm height_mm margin_top_mm margin_bottom_mm margin_left_mm margin_right_mm]
final class PdfRenderer: NSObject, WKNavigationDelegate {
    private let inputURL: URL
    private let outputURL: URL
    private let widthPt: CGFloat
    private let heightPt: CGFloat
    private let marginTopPt: CGFloat
    private let marginBottomPt: CGFloat
    private let marginLeftPt: CGFloat
    private let marginRightPt: CGFloat
    private var window: NSWindow?
    private var webView: WKWebView?
    private var finished = false

    init(
        inputURL: URL,
        outputURL: URL,
        widthMm: Double,
        heightMm: Double,
        marginTopMm: Double,
        marginBottomMm: Double,
        marginLeftMm: Double,
        marginRightMm: Double
    ) {
        let mmToPt = 72.0 / 25.4
        self.inputURL = inputURL
        self.outputURL = outputURL
        self.widthPt = CGFloat(widthMm * mmToPt)
        self.heightPt = CGFloat(heightMm * mmToPt)
        self.marginTopPt = CGFloat(marginTopMm * mmToPt)
        self.marginBottomPt = CGFloat(marginBottomMm * mmToPt)
        self.marginLeftPt = CGFloat(marginLeftMm * mmToPt)
        self.marginRightPt = CGFloat(marginRightMm * mmToPt)
        super.init()
    }

    func start() {
        let contentW = max(200.0, widthPt - marginLeftPt - marginRightPt)
        let contentH = max(200.0, heightPt - marginTopPt - marginBottomPt)
        let frame = NSRect(x: 0, y: 0, width: contentW, height: contentH)

        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()

        let wv = WKWebView(frame: frame, configuration: config)
        wv.navigationDelegate = self
        self.webView = wv

        let win = NSWindow(
            contentRect: NSRect(x: -16000, y: -16000, width: contentW, height: contentH),
            styleMask: [.borderless],
            backing: .buffered,
            defer: false
        )
        win.contentView = wv
        win.orderBack(nil)
        self.window = win

        // Watchdog timeout so a malformed page never hangs the desktop app
        DispatchQueue.main.asyncAfter(deadline: .now() + 25.0) { [weak self] in
            guard let self = self, !self.finished else { return }
            self.fail("WebKit PDF 渲染超时（25s）", code: 124)
        }

        wv.loadFileURL(inputURL, allowingReadAccessTo: inputURL.deletingLastPathComponent())
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        // Wait for embedded KaTeX/web fonts to settle before printing
        let js = "(document.fonts && document.fonts.ready) ? document.fonts.ready.then(() => 1) : 1"
        webView.evaluateJavaScript(js) { [weak self] _, _ in
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) {
                self?.runPrint(webView)
            }
        }
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        fail("页面加载失败: \(error.localizedDescription)", code: 2)
    }

    func webView(
        _ webView: WKWebView,
        didFailProvisionalNavigation navigation: WKNavigation!,
        withError error: Error
    ) {
        fail("页面预加载失败: \(error.localizedDescription)", code: 3)
    }

    private func runPrint(_ webView: WKWebView) {
        guard !finished else { return }

        let printInfo = NSPrintInfo.shared.copy() as! NSPrintInfo
        printInfo.paperSize = NSSize(width: widthPt, height: heightPt)
        printInfo.topMargin = marginTopPt
        printInfo.bottomMargin = marginBottomPt
        printInfo.leftMargin = marginLeftPt
        printInfo.rightMargin = marginRightPt
        printInfo.isHorizontallyCentered = false
        printInfo.isVerticallyCentered = false
        printInfo.horizontalPagination = .fit
        printInfo.verticalPagination = .automatic
        printInfo.jobDisposition = .save
        printInfo.dictionary()[NSPrintInfo.AttributeKey.jobSavingURL] = outputURL
        printInfo.dictionary()[NSPrintInfo.AttributeKey.headerAndFooter] = false

        let op = webView.printOperation(with: printInfo)
        op.showsPrintPanel = false
        op.showsProgressPanel = false
        op.runModal(
            for: window!,
            delegate: self,
            didRun: #selector(printOperationDidRun(_:success:contextInfo:)),
            contextInfo: nil
        )
    }

    @objc private func printOperationDidRun(
        _ operation: NSPrintOperation,
        success: Bool,
        contextInfo: UnsafeMutableRawPointer?
    ) {
        guard !finished else { return }
        finished = true
        if success && FileManager.default.fileExists(atPath: outputURL.path) {
            exit(0)
        } else {
            fputs("NSPrintOperation 未能生成 PDF 文件\n", stderr)
            exit(4)
        }
    }

    private func fail(_ message: String, code: Int32) {
        guard !finished else { return }
        finished = true
        fputs("\(message)\n", stderr)
        exit(code)
    }
}

let args = CommandLine.arguments
guard args.count >= 3 else {
    fputs("Usage: lmdoc-html2pdf <input.html> <output.pdf> [w_mm h_mm mt_mm mb_mm ml_mm mr_mm]\n", stderr)
    exit(64)
}

let inputURL = URL(fileURLWithPath: args[1]).standardizedFileURL
let outputURL = URL(fileURLWithPath: args[2]).standardizedFileURL

func parseArg(_ idx: Int, defaultVal: Double) -> Double {
    guard args.count > idx, let v = Double(args[idx]), v.isFinite, v > 0 else {
        return defaultVal
    }
    return v
}

let wMm = parseArg(3, defaultVal: 210.0)
let hMm = parseArg(4, defaultVal: 297.0)
let mtMm = parseArg(5, defaultVal: 25.4)
let mbMm = parseArg(6, defaultVal: 25.4)
let mlMm = parseArg(7, defaultVal: 25.4)
let mrMm = parseArg(8, defaultVal: 25.4)

let parentDir = outputURL.deletingLastPathComponent()
try? FileManager.default.createDirectory(at: parentDir, withIntermediateDirectories: true)
if FileManager.default.fileExists(atPath: outputURL.path) {
    try? FileManager.default.removeItem(at: outputURL)
}

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)

let renderer = PdfRenderer(
    inputURL: inputURL,
    outputURL: outputURL,
    widthMm: wMm,
    heightMm: hMm,
    marginTopMm: mtMm,
    marginBottomMm: mbMm,
    marginLeftMm: mlMm,
    marginRightMm: mrMm
)
renderer.start()
app.run()
