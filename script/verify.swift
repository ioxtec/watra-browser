// Confirm that the release secret matches the public key embedded in the app.
import CryptoKit
import Foundation

let args = CommandLine.arguments
let archive = try Data(contentsOf: URL(fileURLWithPath: args[3]))
guard let key = Data(base64Encoded: args[1]),
      let signature = Data(base64Encoded: args[2]),
      try Curve25519.Signing.PublicKey(rawRepresentation: key)
        .isValidSignature(signature, for: archive) else {
    FileHandle.standardError.write(Data("Sparkle signature does not match the application public key\n".utf8))
    exit(1)
}
