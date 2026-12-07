import ConicCore

func coreKey(keyCode: UInt16, characters: String?) -> Key? {
    switch keyCode {
    case 49: return .space
    case 123: return .left
    case 124: return .right
    case 125: return .down
    case 126: return .up
    case 53: return .escape
    case 51: return .backspace
    default:
        guard let c = characters, c.count == 1, let s = c.unicodeScalars.first,
            s.isASCII, s.properties.isAlphabetic
        else { return nil }
        return .letter(letter: c.uppercased())
    }
}
