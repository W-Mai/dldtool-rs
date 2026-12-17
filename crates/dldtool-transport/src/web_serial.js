export function supported() {
  return typeof navigator !== "undefined" && !!navigator.serial;
}
export async function requestPort() {
  if (!supported()) throw new Error("Web Serial requires a supported browser and secure context");
  return new SerialConnection(await navigator.serial.requestPort());
}
export class SerialConnection {
  constructor(port) {
    this.port = port;
    this.opened = false;
    this.reader = null;
    this.writer = null;
    this.pending = null;
    this.buffer = new Uint8Array();
    this.signals = {};
  }
  async open(baud) {
    if (this.opened || !baud) throw new Error("Port already open or invalid baud");
    await this.port.open({ baudRate: baud, dataBits: 8, stopBits: 1, parity: "none", flowControl: "none" });
    this.opened = true;
    try {
      this.reader = this.port.readable.getReader();
      this.writer = this.port.writable.getWriter();
      if (Object.keys(this.signals).length) await this.port.setSignals(this.signals);
    } catch (e) { await this.close(); throw e; }
  }
  async close() {
    let error;
    if (this.reader) {
      try { await this.reader.cancel(); } catch (e) { error = e; }
      try { this.reader.releaseLock(); } catch (e) { error ??= e; }
      this.reader = null;
    }
    this.pending = null;
    this.buffer = new Uint8Array();
    if (this.writer) {
      try { await this.writer.close(); } catch (e) { error ??= e; }
      try { this.writer.releaseLock(); } catch (e) { error ??= e; }
      this.writer = null;
    }
    if (this.opened) {
      try { await this.port.close(); this.opened = false; } catch (e) { error ??= e; }
    }
    if (error) throw error;
  }
  async baud(rate) { await this.close(); await this.open(rate); }
  async signal(name, value) {
    if (!this.opened) throw new Error("Port is closed");
    await this.port.setSignals({ [name]: value });
    this.signals[name] = value;
  }
  async write(data) {
    if (!this.writer) throw new Error("Port is closed");
    // Copy before awaiting: WASM memory views can be invalidated by later allocations.
    await this.writer.write(new Uint8Array(data));
  }
  async pull(timeout) {
    if (!this.reader) throw new Error("Port is closed");
    // A timeout must not create a second reader or lose the eventual first result.
    this.pending ??= this.reader.read();
    let timer;
    try {
      const result = await Promise.race([this.pending, new Promise((_, reject) => {
        timer = setTimeout(() => reject(new Error("DLD_READ_TIMEOUT")), Math.max(0, timeout));
      })]);
      this.pending = null;
      if (result.done) throw new Error("Serial port disconnected");
      const combined = new Uint8Array(this.buffer.length + result.value.length);
      combined.set(this.buffer); combined.set(result.value, this.buffer.length);
      this.buffer = combined;
    } finally { clearTimeout(timer); }
  }
  async read(length, timeout, exact) {
    if (!this.opened) throw new Error("Port is closed");
    if (!length) return new Uint8Array();
    const deadline = performance.now() + timeout;
    while (this.buffer.length < (exact ? length : 1)) {
      try { await this.pull(Math.max(0, deadline - performance.now())); }
      catch (e) { if (!exact && e.message === "DLD_READ_TIMEOUT") return new Uint8Array(); throw e; }
      if (performance.now() >= deadline && this.buffer.length < (exact ? length : 1)) {
        if (!exact) return new Uint8Array();
        throw new Error("DLD_READ_TIMEOUT");
      }
    }
    const count = Math.min(length, this.buffer.length);
    const result = this.buffer.slice(0, count);
    this.buffer = this.buffer.slice(count);
    return result;
  }
  async flush() {
    if (!this.reader) throw new Error("Port is closed");
    await this.reader.cancel();
    this.reader.releaseLock();
    this.pending = null;
    this.buffer = new Uint8Array();
    this.reader = this.port.readable.getReader();
  }
}
