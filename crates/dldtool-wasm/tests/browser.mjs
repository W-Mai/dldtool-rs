import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import init, { DldTool, get_version, programmer_info, is_web_serial_supported } from '../../../target/web-pkg/dldtool_wasm.js';
await init({ module_or_path: await readFile(new URL('../../../target/web-pkg/dldtool_wasm_bg.wasm', import.meta.url)) });

function crc32(bytes) {
  let crc = 0xffffffff;
  for (const byte of bytes) { crc ^= byte; for (let n=0;n<8;n++) crc = (crc>>>1) ^ ((crc&1) ? 0xedb88320 : 0); }
  return (crc ^ 0xffffffff) >>> 0;
}
function word(bytes, offset=0) { return new DataView(bytes.buffer,bytes.byteOffset,bytes.byteLength).getUint32(offset,true); }
function le32(value) { const a=new Uint8Array(4); new DataView(a.buffer).setUint32(0,value,true); return [...a]; }
function programmer() {
  const b=new Uint8Array(0x61c+8+4); const v=new DataView(b.buffer);
  v.setUint32(0,0xbe57ec1c,true); v.setUint16(4,1,true); v.setUint16(6,5,true);
  b.set([1,2,3,4,5,6,7,8],0x61c); v.setUint32(b.length-4,0x0410061c,true); return b;
}
class Device {
  events=[]; flash=[]; writes=[]; waiting=null; memory=0x12345678; bootmode=0x0000a55a;
  async open({baudRate}) {
    const first=this.events.length===0;
    this.events.push(['open',baudRate]);
    this.readable=new ReadableStream({start:c=>{this.controller=c;}});
    this.writable=new WritableStream({write:data=>this.accept(new Uint8Array(data))});
    if(first) this.reply(0x50,9,[0,5,0]);
  }
  async close() { assert.equal(this.readable.locked,false); assert.equal(this.writable.locked,false); this.events.push(['close']); }
  async setSignals(value) { this.events.push(['signals',value]); }
  reply(kind,seq,payload) {
    const a=[0xbe,kind,seq,payload.length,...payload]; a.push((~a.reduce((sum,b)=>sum+b,0))&255);
    this.controller.enqueue(new Uint8Array(a.slice(0,2)));
    this.controller.enqueue(new Uint8Array(a.slice(2)));
  }
  accept(data) {
    this.writes.push([...data]);
    if(this.waiting) {
      const w=this.waiting; w.bytes.push(...data);
      assert.ok(w.bytes.length<=w.len);
      if(w.bytes.length===w.len) {
        assert.equal(crc32(w.bytes),w.crc);
        if(w.kind===0x62) this.flash.push(...w.bytes);
        this.reply(w.kind,w.seq,w.kind===0x54 ? [0x20] : [0x60,w.index&255,w.index>>>8]);
        this.waiting=null;
      }
      return;
    }
    assert.equal(data[0],0xbe); assert.equal(data.length,data[3]+5);
    assert.equal(data.reduce((sum,b)=>sum+b,0)&255,255);
    const [_,kind,seq]=data; const payload=data.slice(4,-1);
    switch(kind) {
      case 0x50: assert.deepEqual([...payload],[1]); this.reply(kind,seq,[2,5,0]); break;
      case 0x53:
        assert.equal(word(payload),0x0410061c); this.codeLen=word(payload,4); this.codeCrc=word(payload,8);
        this.reply(kind,seq,[0]); break;
      case 0x54:
        assert.equal(seq,0xa2); assert.deepEqual([...payload],[0,0,0]);
        this.waiting={kind,seq,len:this.codeLen,crc:this.codeCrc,bytes:[]}; break;
      case 0x55: assert.equal(payload.length,0); this.reply(0x60,0,[5,1,0,0x10,0,0]); break;
      case 0x65:
        switch(payload[0]) {
          case 0x14: this.reply(kind,seq,[0,1,0,1]); break;
          case 0x11: this.reply(kind,seq,[0,0x85,0x60,0x18]); break;
          case 0x12: this.reply(kind,seq,[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16]); break;
          case 0x13: this.reply(kind,seq,[0,...le32(0x400000)]); break;
          case 0x21:
          case 0x31:
          case 0x41:
          case 0x43:
          case 0x61:
            this.events.push(['flash_cmd',payload[0],...payload.slice(1)]);
            this.reply(kind,seq,[0]); break;
          case 0x44:
            this.events.push(['sec_read',word(payload,1),payload[5]]);
            this.reply(kind,seq,[0,...Array.from({length:payload[5]},(_,i)=>0xa0+i)]); break;
          default: throw new Error(`Unexpected flash cmd ${payload[0]}`);
        }
        break;
      case 0x66:
        assert.equal(payload.length,4);
        this.reply(kind,seq,[0,...le32(word(payload)&0xfffff000),...le32(0x1000)]); break;
      case 0x61:
      case 0x67:
        this.total=word(payload,4); this.reply(kind,seq,[0]); break;
      case 0x62:
      case 0x68:
        assert.equal(payload.length,11);
        this.waiting={kind,seq,len:word(payload),crc:word(payload,4),index:payload[8]|payload[9]<<8,bytes:[]}; break;
      case 1: this.reply(kind,seq,[0,...le32(this.memory)]); break;
      case 2: this.memory=word(payload,4); this.reply(kind,seq,[0]); break;
      case 3: {
        const len=word(payload,4);
        this.reply(kind,seq,[0]);
        this.controller.enqueue(Uint8Array.from({length:len},(_,i)=>(i+1)&255));
        break;
      }
      case 0x84:
        if(payload[0]===1) this.reply(kind,seq,[0,0x34,0x12]);
        else if(payload[0]===2) { this.events.push(['efuse_write',payload[1],payload[2]|(payload[3]<<8)]); this.reply(kind,seq,[0]); }
        else throw new Error(`Unexpected efuse op ${payload[0]}`);
        break;
      case 0:
        this.events.push(['sys',payload[0]]);
        if(payload[0]===0xe3) { this.reply(kind,seq,[0,...le32(this.bootmode)]); }
        else if(payload[0]===0xe1) { this.bootmode=(this.bootmode|word(payload,1))>>>0; this.reply(kind,seq,[0]); }
        else if(payload[0]===0xe2) { this.bootmode=(this.bootmode&(~word(payload,1)))>>>0; this.reply(kind,seq,[0]); }
        else { this.reply(kind,seq,[0]); }
        break;
      default: throw new Error(`Unexpected type ${kind}`);
    }
  }
}
function selectDevice(device) {
  Object.defineProperty(globalThis,'navigator',{configurable:true,value:{serial:{requestPort:async()=>device}}});
}

test('generated WASM API performs a complete flash with baud reopen and progress',async()=>{
  const device=new Device(); selectDevice(device); const tool=new DldTool();
  assert.equal(is_web_serial_supported(),true); assert.equal(get_version(),'0.1.0');
  const info=programmer_info(programmer()); assert.equal(info.code_address,0x0410061c); assert.equal(info.code_len,8);
  await tool.connect(921600);
  const image=new Uint8Array(4101).fill(0xa5); const progress=[];
  await tool.flash_firmware(programmer(),[{addr:0x10000000,data:image}],{pgm_rate:2000000,reboot:true},(done,total,index)=>progress.push([done,total,index]));
  assert.deepEqual(device.flash,[...image]); assert.deepEqual(progress,[[0,4101,0],[4096,4101,0],[4101,4101,0]]);
  assert.ok(device.events.some(e=>e[0]==='open'&&e[1]===2000000));
  assert.ok(device.events.some(e=>e[0]==='sys'&&e[1]===0xf1));
  await tool.close(); tool.free();
});
test('staged API returns memory/eFuse values and rejects concurrent operations',async()=>{
  const device=new Device();selectDevice(device);const tool=new DldTool();await tool.connect(921600);
  const sync=tool.sync();
  await assert.rejects(tool.close(),e=>String(e).includes('in progress')); await sync;
  await tool.run_programmer(programmer());
  assert.equal(await tool.read32(0x20000000),0x12345678);
  await tool.write32(0x20000000,7); assert.equal(await tool.read32(0x20000000),7);
  assert.equal(await tool.efuse_read(2),0x1234);
  await tool.close();tool.free();
});
test('cancel during progress prevents subsequent sectors and releases stream locks',async()=>{
  const device=new Device();selectDevice(device);const tool=new DldTool();await tool.connect(921600);
  await assert.rejects(tool.flash_firmware(programmer(),[{addr:0x10000000,data:new Uint8Array(4101)}],{},()=>tool.cancel()),e=>String(e).includes('cancelled'));
  assert.equal(device.flash.length,0); assert.match(tool.last_error(),/cancelled/);
  assert.equal(device.events.at(-1)[0],'close');await tool.close();tool.free();
});
test('cancellation from the final progress event is not reported as success',async()=>{
  const device=new Device();selectDevice(device);const tool=new DldTool();await tool.connect(921600);
  await tool.sync();await tool.run_programmer(programmer());
  await assert.rejects(tool.burn_file(0x10000000,new Uint8Array(5),(done,total)=>{if(done===total)tool.cancel();}),e=>String(e).includes('cancelled'));
  assert.equal(device.events.at(-1)[0],'close');await tool.close();tool.free();
});
test('progress exceptions and invalid configurations reject rather than disappearing',async()=>{
  const device=new Device();selectDevice(device);const tool=new DldTool();await tool.connect(921600);
  await assert.rejects(tool.flash_firmware(programmer(),[],{}),e=>String(e).includes('empty'));
  await assert.rejects(tool.flash_firmware(programmer(),[{addr:0x10000000,data:new Uint8Array(4)}],{reboot:true,flash_boot:true}),e=>String(e).includes('invalid flash configuration'));
  assert.equal(device.writes.length,0);
  await assert.rejects(tool.flash_firmware(programmer(),[{addr:0x10000000,data:new Uint8Array(5)}],{},()=>{throw new Error('callback failure');}),e=>String(e).includes('callback'));
  assert.equal(device.events.at(-1)[0],'close'); await tool.close();tool.free();
});

test('browser API queries flash info, bulk/security reads, bootmode, and enforces confirmation & finalizers',async()=>{
  const device=new Device();selectDevice(device);const tool=new DldTool();await tool.connect(921600);
  await tool.sync();await tool.run_programmer(programmer());

  const info=await tool.flash_info(undefined);
  assert.equal(info.controllers.count,1);
  assert.deepEqual(info.chips[0].jedec_id,[0x85,0x60,0x18]);
  assert.equal(info.chips[0].size,0x400000);
  assert.equal(info.chips[0].unique_id.length,16);
  // Cached ID and size queries return without extra serial packets.
  const writesBefore=device.writes.length;
  assert.deepEqual([...await tool.flash_id(undefined)],[0x85,0x60,0x18]);
  assert.equal(await tool.flash_size(undefined),0x400000);
  assert.equal(device.writes.length,writesBefore);

  const secInfo=await tool.sector_info(0x10040123);
  assert.equal(secInfo.sector_addr,0x10040000);
  assert.equal(secInfo.sector_len,0x1000);

  const bulk=await tool.bulk_read(0x20000000,6);
  assert.deepEqual([...bulk],[1,2,3,4,5,6]);

  const secBytes=await tool.sec_reg_read(0x1000,4,undefined);
  assert.deepEqual([...secBytes],[0xa0,0xa1,0xa2,0xa3]);

  assert.equal(await tool.get_bootmode(),0x0000a55a);
  await tool.set_bootmode(0x10000000);
  assert.equal(await tool.get_bootmode(),0x1000a55a);
  await tool.clear_bootmode(0x0000005a);
  assert.equal(await tool.get_bootmode(),0x1000a500);

  // Irreversible operations require explicit confirm=true and do not close the session on guard rejection.
  await assert.rejects(tool.erase_chip(undefined,false),e=>String(e).includes('explicit confirmation'));
  await assert.rejects(tool.efuse_write(3,0x1234,false),e=>String(e).includes('explicit confirmation'));
  await assert.rejects(tool.sec_reg_lock(0x1000,256,false),e=>String(e).includes('explicit confirmation'));
  await tool.erase_chip(undefined,true);
  await tool.efuse_write(3,0x1234,true);
  await tool.sec_reg_lock(0x1000,256,true);

  // Finalizer flash_boot transitions programmer ready=false while leaving transport open until close().
  await tool.flash_boot();
  assert.ok(device.events.some(e=>e[0]==='sys'&&e[1]===0xf3));
  await assert.rejects(tool.read32(0x20000000),e=>String(e).includes('programmer is not ready'));
  assert.ok(!device.events.some(e=>e[0]==='close'));
  await tool.close();
  assert.equal(device.events.at(-1)[0],'close');
  tool.free();
});
