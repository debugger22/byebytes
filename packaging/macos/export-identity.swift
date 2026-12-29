// Writes one Developer ID certificate and its private key to standard output as a .p12 file.
// macOS asks for permission first. The password comes from P12_PASSWORD.
import Foundation
import Security

func stop(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}

let environment = ProcessInfo.processInfo.environment
guard let password = environment["P12_PASSWORD"], password.count >= 20 else { stop("P12_PASSWORD is missing or too short.") }

var query: [CFString: Any] = [kSecClass: kSecClassIdentity, kSecMatchLimit: kSecMatchLimitAll, kSecReturnRef: true]
if let path = environment["SIGNING_KEYCHAIN"] {
    var keychain: SecKeychain?
    guard SecKeychainOpen(path, &keychain) == errSecSuccess, let keychain else { stop("Could not open \(path).") }
    query[kSecMatchSearchList] = [keychain]
}
var found: CFTypeRef?
guard SecItemCopyMatching(query as CFDictionary, &found) == errSecSuccess, let all = found as? [SecIdentity] else { stop("Your keychain has no certificates with private keys.") }

func name(_ identity: SecIdentity) -> String {
    var certificate: SecCertificate?
    guard SecIdentityCopyCertificate(identity, &certificate) == errSecSuccess, let certificate else { return "" }
    return SecCertificateCopySubjectSummary(certificate) as String? ?? ""
}
let team = environment["SIGNING_TEAM"].map { "(\($0))" }
let wanted = all.filter { name($0).hasPrefix("Developer ID Application:") && (team == nil || name($0).hasSuffix(team!)) }
guard let identity = wanted.first else { stop("Your keychain has no Developer ID Application certificate with its private key.") }
guard wanted.count == 1 else { stop("There is more than one: \(wanted.map(name).joined(separator: ", ")). Set SIGNING_TEAM to the team ID you want.") }
FileHandle.standardError.write(Data("Using \(name(identity))\n".utf8))

var options = SecItemImportExportKeyParameters()
options.version = UInt32(SEC_KEY_IMPORT_EXPORT_PARAMS_VERSION)
options.passphrase = Unmanaged.passRetained(password as CFString)
var file: CFData?
let status = SecItemExport(identity, .formatPKCS12, [], &options, &file)
guard status == errSecSuccess, let file else { stop("macOS did not allow the export: \(SecCopyErrorMessageString(status, nil) as String? ?? "\(status)")") }
FileHandle.standardOutput.write(file as Data)
