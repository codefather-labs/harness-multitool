"""A small stand-in for pyte (journal#2105): enough of a VT100 screen for reading a ratatui frame in a
pty test where pyte is not installed. It knows cursor positioning (CUP, CUU/CUD/CUF/CUB, CR, LF),
erasing (ED, EL) and skips every other escape (SGR, modes, OSC). Wide characters take two cells.
The same face as pyte's: Screen(cols, rows).display, ByteStream(screen).feed(bytes)."""
import re, unicodedata

class Screen:
    def __init__(self, cols, rows):
        self.columns, self.lines = cols, rows
        self.buf = [[" "] * cols for _ in range(rows)]
        self.x = self.y = 0
    @property
    def display(self):
        return ["".join(c for c in row if c is not None) for row in self.buf]
    def put(self, ch):
        w = 2 if unicodedata.east_asian_width(ch) in ("W", "F") else (0 if unicodedata.combining(ch) else 1)
        if w == 0:
            return
        if self.x + w > self.columns:
            self.x, self.y = 0, min(self.y + 1, self.lines - 1)
        self.buf[self.y][self.x] = ch
        if w == 2 and self.x + 1 < self.columns:
            self.buf[self.y][self.x + 1] = None
        self.x += w

CSI = re.compile(rb"\x1b\[([0-9;?<>=]*)([ -/]*)([@-~])")
OSC = re.compile(rb"\x1b\][^\x07\x1b]*(\x07|\x1b\\\\)")

class ByteStream:
    def __init__(self, screen):
        self.s, self.pending = screen, b""
    def feed(self, data):
        data = self.pending + data
        self.pending = b""
        i, s = 0, self.s
        while i < len(data):
            b = data[i]
            if b == 0x1b:
                m = CSI.match(data, i)
                if m:
                    self.csi(m.group(1).decode(), m.group(3).decode()); i = m.end(); continue
                m = OSC.match(data, i)
                if m:
                    i = m.end(); continue
                if i + 1 >= len(data) or (data[i + 1:i + 2] == b"[" and not CSI.match(data, i)) or data[i + 1:i + 2] == b"]":
                    self.pending = data[i:]; return
                i += 2; continue
            if b == 0x0d: s.x = 0; i += 1; continue
            if b == 0x0a: s.y = min(s.y + 1, s.lines - 1); i += 1; continue
            if b < 0x20: i += 1; continue
            n = 1 if b < 0x80 else 2 if b < 0xe0 else 3 if b < 0xf0 else 4
            if i + n > len(data):
                self.pending = data[i:]; return
            s.put(data[i:i + n].decode("utf-8", "replace")); i += n
    def csi(self, params, final):
        s = self.s
        nums = [int(p) if p.isdigit() else 0 for p in params.lstrip("?").split(";")] if params else []
        n = (nums[0] or 1) if nums else 1
        if final in "Hf":
            row = (nums[0] if nums and nums[0] else 1); col = (nums[1] if len(nums) > 1 and nums[1] else 1)
            s.y, s.x = min(row - 1, s.lines - 1), min(col - 1, s.columns - 1)
        elif final == "A": s.y = max(0, s.y - n)
        elif final == "B": s.y = min(s.lines - 1, s.y + n)
        elif final == "C": s.x = min(s.columns - 1, s.x + n)
        elif final == "D": s.x = max(0, s.x - n)
        elif final == "G": s.x = min(s.columns - 1, n - 1)
        elif final == "J":
            mode = nums[0] if nums else 0
            if mode == 2 or mode == 3: s.buf = [[" "] * s.columns for _ in range(s.lines)]
            elif mode == 0:
                s.buf[s.y][s.x:] = [" "] * (s.columns - s.x)
                for r in range(s.y + 1, s.lines): s.buf[r] = [" "] * s.columns
        elif final == "K":
            mode = nums[0] if nums else 0
            if mode == 0: s.buf[s.y][s.x:] = [" "] * (s.columns - s.x)
            elif mode == 2: s.buf[s.y] = [" "] * s.columns
