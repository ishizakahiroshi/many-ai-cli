pub const MAX_LINE_BYTES: usize = 1 << 20;
/// Go bufio.Reader's 64KiB ReadLine framing, including CR at a buffer boundary.
/// Every piece is drained. A boundary CR can defer delivery by one reader chunk,
/// so the reference's effective pending bound is MAX_LINE_BYTES + 64KiB - 1.
#[derive(Default)]
pub struct LineFramer {
    pending: Vec<u8>,
    chunk: Vec<u8>,
}
impl LineFramer {
    pub fn push(&mut self, bytes: &[u8], mut on_line: impl FnMut(&[u8])) {
        const READ_BUFFER: usize = 64 * 1024;
        for &byte in bytes {
            if byte == b'\n' {
                if self.chunk.last() == Some(&b'\r') {
                    self.chunk.pop();
                }
                self.pending.extend_from_slice(&self.chunk);
                self.chunk.clear();
                on_line(&self.pending);
                self.pending.clear();
            } else {
                self.chunk.push(byte);
                if self.chunk.len() == READ_BUFFER {
                    // ReadLine unreads a trailing CR on ErrBufferFull; the next
                    // fragment decides whether it is data or the CRLF delimiter.
                    let cr = self.chunk.last() == Some(&b'\r');
                    let end = self.chunk.len() - usize::from(cr);
                    self.pending.extend_from_slice(&self.chunk[..end]);
                    self.chunk.clear();
                    if cr {
                        self.chunk.push(b'\r');
                    }
                    if self.pending.len() >= MAX_LINE_BYTES {
                        on_line(&self.pending);
                        self.pending.clear();
                    }
                }
            }
        }
    }
    pub fn finish(&mut self, mut on_line: impl FnMut(&[u8])) {
        self.pending.extend_from_slice(&self.chunk);
        self.chunk.clear();
        if !self.pending.is_empty() {
            on_line(&self.pending);
            self.pending.clear();
        }
    }
    pub fn clear(&mut self) {
        self.pending.clear();
        self.chunk.clear();
    }
    pub fn pending_bytes(&self) -> usize {
        self.pending.len() + self.chunk.len()
    }
}
