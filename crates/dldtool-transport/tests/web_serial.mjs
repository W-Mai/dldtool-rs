import { test } from 'node:test';
import assert from 'node:assert/strict';
import { SerialConnection } from '../src/web_serial.js';

class Port {
  events = [];
  async open(options) {
    this.events.push(['open', options.baudRate]);
    this.readable = new ReadableStream({ start: c => { this.controller = c; } });
    this.writable = new WritableStream({ write: data => this.events.push(['write', [...data]]) });
  }
  async close() {
    assert.equal(this.readable.locked, false);
    assert.equal(this.writable.locked, false);
    this.events.push(['close']);
  }
  async setSignals(signals) { this.events.push(['signals', signals]); }
}

test('timeouts retain a pending read and partial exact-read bytes', async () => {
  const port = new Port(); const serial = new SerialConnection(port);
  await serial.open(921600);
  port.controller.enqueue(new Uint8Array([1, 2]));
  await assert.rejects(serial.read(4, 5, true), /DLD_READ_TIMEOUT/);
  const pending = serial.pending;
  await assert.rejects(serial.read(4, 5, true), /DLD_READ_TIMEOUT/);
  assert.equal(serial.pending, pending);
  port.controller.enqueue(new Uint8Array([3, 4, 5]));
  assert.deepEqual([...await serial.read(4, 100, true)], [1, 2, 3, 4]);
  assert.deepEqual([...await serial.read(9, 100, false)], [5]);
  await serial.close();
});
test('baud change releases locks and restores signal configuration', async () => {
  const port = new Port(); const serial = new SerialConnection(port);
  await serial.open(921600);
  await serial.signal('requestToSend', true);
  await serial.write(new Uint8Array([7, 8]));
  await serial.baud(2000000);
  assert.deepEqual(port.events, [['open',921600],['signals',{requestToSend:true}],['write',[7,8]],['close'],['open',2000000],['signals',{requestToSend:true}]]);
  await serial.close(); await serial.close();
  await assert.rejects(serial.write(new Uint8Array([1])), /closed/);
});
test('close releases both locks even after reader cancellation fails', async () => {
  const port = new Port(); const serial = new SerialConnection(port);
  await serial.open(921600);
  serial.reader.cancel = async () => { throw new Error('cancel failed'); };
  await assert.rejects(serial.close(), /cancel failed/);
  assert.equal(port.events.at(-1)[0], 'close');
});
