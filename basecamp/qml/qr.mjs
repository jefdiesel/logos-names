// A QR code made in the app, as rows of "0"/"1" for the QrCode component (QML has no QR
// library, and the names module has none either). Byte mode, error correction M, the smallest
// version that fits (1-40), the mask with the lowest penalty: the algorithm of Project Nayuki's
// QR Code generator (MIT), written for QML's JavaScript (no BigInt, no typed arrays needed).
// Names 0.21.6: the Receive screen's code for a LEZ account (`lez:<account id>`).

var ECC_M_PER_BLOCK = [-1, 10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28]
var ECC_M_BLOCKS = [-1, 1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49]
var ECC_M_FORMAT = 0   // the format bits of level M

function utf8(text) {
    var out = []
    var s = String(text)
    for (var i = 0; i < s.length; i++) {
        var c = s.charCodeAt(i)
        if (c >= 0xd800 && c < 0xdc00 && i + 1 < s.length) {
            var d = s.charCodeAt(i + 1)
            if (d >= 0xdc00 && d < 0xe000) {
                c = 0x10000 + ((c - 0xd800) << 10) + (d - 0xdc00)
                i++
            }
        }
        if (c < 0x80)
            out.push(c)
        else if (c < 0x800)
            out.push(0xc0 | (c >> 6), 0x80 | (c & 63))
        else if (c < 0x10000)
            out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63))
        else
            out.push(0xf0 | (c >> 18), 0x80 | ((c >> 12) & 63), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63))
    }
    return out
}

function rawModules(ver) {
    var result = (16 * ver + 128) * ver + 64
    if (ver >= 2) {
        var numAlign = Math.floor(ver / 7) + 2
        result -= (25 * numAlign - 10) * numAlign - 55
        if (ver >= 7)
            result -= 36
    }
    return result
}

function dataCodewords(ver) {
    return Math.floor(rawModules(ver) / 8) - ECC_M_PER_BLOCK[ver] * ECC_M_BLOCKS[ver]
}

function gfMul(x, y) {
    var z = 0
    for (var i = 7; i >= 0; i--) {
        z = (z << 1) ^ ((z >>> 7) * 0x11d)
        z ^= ((y >>> i) & 1) * x
    }
    return z & 0xff
}

function rsDivisor(degree) {
    var result = []
    for (var i = 0; i < degree - 1; i++)
        result.push(0)
    result.push(1)
    var root = 1
    for (var k = 0; k < degree; k++) {
        for (var j = 0; j < result.length; j++) {
            result[j] = gfMul(result[j], root)
            if (j + 1 < result.length)
                result[j] ^= result[j + 1]
        }
        root = gfMul(root, 0x02)
    }
    return result
}

function rsRemainder(data, divisor) {
    var result = divisor.map(function() { return 0 })
    for (var i = 0; i < data.length; i++) {
        var factor = data[i] ^ result.shift()
        result.push(0)
        for (var j = 0; j < divisor.length; j++)
            result[j] ^= gfMul(divisor[j], factor)
    }
    return result
}

function withEcc(data, ver) {
    var numBlocks = ECC_M_BLOCKS[ver]
    var eccLen = ECC_M_PER_BLOCK[ver]
    var raw = Math.floor(rawModules(ver) / 8)
    var numShort = numBlocks - raw % numBlocks
    var shortLen = Math.floor(raw / numBlocks)
    var divisor = rsDivisor(eccLen)
    var blocks = []
    for (var i = 0, k = 0; i < numBlocks; i++) {
        var dat = data.slice(k, k + shortLen - eccLen + (i < numShort ? 0 : 1))
        k += dat.length
        var ecc = rsRemainder(dat, divisor)
        if (i < numShort)
            dat.push(0)
        blocks.push(dat.concat(ecc))
    }
    var result = []
    for (var n = 0; n < blocks[0].length; n++)
        for (var b = 0; b < blocks.length; b++)
            if (n !== shortLen - eccLen || b >= numShort)
                result.push(blocks[b][n])
    return result
}

/// The rows of the QR code for `text`: {size, rows: ["0101…", …], text, version}, or null when
/// it is too long for one.
export function qrRows(text) {
    var bytes = utf8(text)
    var ver = 1
    for (; ver <= 40; ver++) {
        var countBits = ver <= 9 ? 8 : 16
        if (bytes.length < (1 << countBits) && 4 + countBits + 8 * bytes.length <= dataCodewords(ver) * 8)
            break
    }
    if (ver > 40)
        return null
    var bits = []
    var put = function(value, len) { for (var i = len - 1; i >= 0; i--) bits.push((value >>> i) & 1) }
    put(4, 4)
    put(bytes.length, ver <= 9 ? 8 : 16)
    bytes.forEach(function(b) { put(b, 8) })
    var capacity = dataCodewords(ver) * 8
    put(0, Math.min(4, capacity - bits.length))
    put(0, (8 - bits.length % 8) % 8)
    for (var pad = 0xec; bits.length < capacity; pad ^= 0xec ^ 0x11)
        put(pad, 8)
    var data = []
    for (var i = 0; i < bits.length; i += 8) {
        var byte = 0
        for (var j = 0; j < 8; j++)
            byte = (byte << 1) | bits[i + j]
        data.push(byte)
    }
    var codewords = withEcc(data, ver)

    var size = ver * 4 + 17
    var modules = [], fixed = []
    for (var y = 0; y < size; y++) {
        modules.push([])
        fixed.push([])
        for (var x = 0; x < size; x++) {
            modules[y].push(false)
            fixed[y].push(false)
        }
    }
    var set = function(px, py, dark) { modules[py][px] = dark; fixed[py][px] = true }
    // Timing patterns, finders, alignment patterns, the format area and the version.
    for (var t = 0; t < size; t++) {
        set(6, t, t % 2 === 0)
        set(t, 6, t % 2 === 0)
    }
    var finder = function(cx, cy) {
        for (var dy = -4; dy <= 4; dy++)
            for (var dx = -4; dx <= 4; dx++) {
                var dist = Math.max(Math.abs(dx), Math.abs(dy))
                var xx = cx + dx, yy = cy + dy
                if (xx >= 0 && xx < size && yy >= 0 && yy < size)
                    set(xx, yy, dist !== 2 && dist !== 4)
            }
    }
    finder(3, 3)
    finder(size - 4, 3)
    finder(3, size - 4)
    var align = []
    if (ver > 1) {
        var numAlign = Math.floor(ver / 7) + 2
        var step = Math.floor((ver * 8 + numAlign * 3 + 5) / (numAlign * 4 - 4)) * 2
        align = [6]
        for (var pos = size - 7; align.length < numAlign; pos -= step)
            align.splice(1, 0, pos)
    }
    for (var ai = 0; ai < align.length; ai++)
        for (var aj = 0; aj < align.length; aj++) {
            if ((ai === 0 && aj === 0) || (ai === 0 && aj === align.length - 1) || (ai === align.length - 1 && aj === 0))
                continue
            for (var ady = -2; ady <= 2; ady++)
                for (var adx = -2; adx <= 2; adx++)
                    set(align[ai] + adx, align[aj] + ady, Math.max(Math.abs(adx), Math.abs(ady)) !== 1)
        }
    var format = function(mask) {
        var d = (ECC_M_FORMAT << 3) | mask
        var rem = d
        for (var r = 0; r < 10; r++)
            rem = (rem << 1) ^ ((rem >>> 9) * 0x537)
        var f = ((d << 10) | rem) ^ 0x5412
        var bit = function(i) { return ((f >>> i) & 1) !== 0 }
        for (var i = 0; i <= 5; i++)
            set(8, i, bit(i))
        set(8, 7, bit(6))
        set(8, 8, bit(7))
        set(7, 8, bit(8))
        for (var i2 = 9; i2 < 15; i2++)
            set(14 - i2, 8, bit(i2))
        for (var i3 = 0; i3 < 8; i3++)
            set(size - 1 - i3, 8, bit(i3))
        for (var i4 = 8; i4 < 15; i4++)
            set(8, size - 15 + i4, bit(i4))
        set(8, size - 8, true)
    }
    format(0)
    if (ver >= 7) {
        var vrem = ver
        for (var v = 0; v < 12; v++)
            vrem = (vrem << 1) ^ ((vrem >>> 11) * 0x1f25)
        var vbits = (ver << 12) | vrem
        for (var vi = 0; vi < 18; vi++) {
            var dark = ((vbits >>> vi) & 1) !== 0
            var a = size - 11 + vi % 3, b2 = Math.floor(vi / 3)
            set(a, b2, dark)
            set(b2, a, dark)
        }
    }
    // The data, in the zigzag order.
    var bitIndex = 0
    for (var right = size - 1; right >= 1; right -= 2) {
        if (right === 6)
            right = 5
        for (var vert = 0; vert < size; vert++)
            for (var jj = 0; jj < 2; jj++) {
                var cx2 = right - jj
                var upward = ((right + 1) & 2) === 0
                var cy2 = upward ? size - 1 - vert : vert
                if (!fixed[cy2][cx2] && bitIndex < codewords.length * 8) {
                    modules[cy2][cx2] = ((codewords[bitIndex >>> 3] >>> (7 - (bitIndex & 7))) & 1) !== 0
                    bitIndex++
                }
            }
    }
    var flip = function(mask) {
        for (var my = 0; my < size; my++)
            for (var mx = 0; mx < size; mx++) {
                var inv
                switch (mask) {
                case 0: inv = (mx + my) % 2 === 0; break
                case 1: inv = my % 2 === 0; break
                case 2: inv = mx % 3 === 0; break
                case 3: inv = (mx + my) % 3 === 0; break
                case 4: inv = (Math.floor(mx / 3) + Math.floor(my / 2)) % 2 === 0; break
                case 5: inv = (mx * my) % 2 + (mx * my) % 3 === 0; break
                case 6: inv = ((mx * my) % 2 + (mx * my) % 3) % 2 === 0; break
                default: inv = ((mx + my) % 2 + (mx * my) % 3) % 2 === 0
                }
                if (!fixed[my][mx] && inv)
                    modules[my][mx] = !modules[my][mx]
            }
    }
    var best = 0, bestScore = Infinity
    for (var m = 0; m < 8; m++) {
        flip(m)
        format(m)
        var score = penalty(modules, size)
        if (score < bestScore) {
            best = m
            bestScore = score
        }
        flip(m)
    }
    flip(best)
    format(best)
    return {
        size: size,
        version: ver,
        mask: best,
        text: String(text),
        rows: modules.map(function(row) { return row.map(function(d) { return d ? "1" : "0" }).join("") })
    }
}

function penalty(modules, size) {
    var result = 0
    var addHistory = function(run, history) {
        if (history[0] === 0)
            run += size
        history.pop()
        history.unshift(run)
    }
    var countPatterns = function(h) {
        var n = h[1]
        var core = n > 0 && h[2] === n && h[3] === n * 3 && h[4] === n && h[5] === n
        return (core && h[0] >= n * 4 && h[6] >= n ? 1 : 0) + (core && h[6] >= n * 4 && h[0] >= n ? 1 : 0)
    }
    var terminate = function(color, run, history) {
        if (color) {
            addHistory(run, history)
            run = 0
        }
        run += size
        addHistory(run, history)
        return countPatterns(history)
    }
    for (var line = 0; line < 2; line++)
        for (var a = 0; a < size; a++) {
            var color = false, run = 0, history = [0, 0, 0, 0, 0, 0, 0]
            for (var b = 0; b < size; b++) {
                var here = line === 0 ? modules[a][b] : modules[b][a]
                if (here === color) {
                    run++
                    if (run === 5)
                        result += 3
                    else if (run > 5)
                        result++
                } else {
                    addHistory(run, history)
                    if (!color)
                        result += countPatterns(history) * 40
                    color = here
                    run = 1
                }
            }
            result += terminate(color, run, history) * 40
        }
    for (var y = 0; y < size - 1; y++)
        for (var x = 0; x < size - 1; x++) {
            var c = modules[y][x]
            if (c === modules[y][x + 1] && c === modules[y + 1][x] && c === modules[y + 1][x + 1])
                result += 3
        }
    var dark = 0
    for (var yy = 0; yy < size; yy++)
        for (var xx = 0; xx < size; xx++)
            if (modules[yy][xx])
                dark++
    var total = size * size
    var k = Math.ceil(Math.abs(dark * 20 - total * 10) / total) - 1
    result += k * 10
    return result
}

/// What a LEZ account's QR code says: `lez:<account id>`, and for a token added with "Add a
/// token" `lez:<account id>?token=<definition>`. "" for an account that isn't one.
export function receiveText(account, token) {
    var id = String(account || "").trim().replace(/^Public\//, "")
    if (!/^[1-9A-HJ-NP-Za-km-z]{32,44}$/.test(id))
        return ""
    var def = String(token || "").trim()
    return "lez:" + id + (/^[1-9A-HJ-NP-Za-km-z]{32,44}$/.test(def) ? "?token=" + def : "")
}
