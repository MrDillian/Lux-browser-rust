"""Build disposable release copies, then exercise the actual Tao event loop without desktop input.
Run from the Lux root using python tools/stress.py. Requires pwsh, git and Cargo.
"""
import csv
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target" / ("stress-" + time.strftime("%Y%m%d-%H%M%S"))
OUT.mkdir(parents=True)
print(OUT, flush=True)
BASE = "3a0255f"
DRIVER = r"""
    let test_proxy = events.create_proxy();
    std::thread::spawn(move || {
        let start = std::path::Path::new("start");
        while !start.exists() { std::thread::sleep(std::time::Duration::from_millis(50)); }
        let epoch = std::time::Instant::now();
        let wait = |ms| std::thread::sleep(std::time::Duration::from_millis(ms).saturating_sub(epoch.elapsed()));
        for cycle in 0..5 {
            for i in 0..10 {
                wait(cycle * 120000 + 1000 + i * 3000);
                if test_proxy.send_event(Action::Stress(cycle,i,true)).is_err(){return}
            }
            for i in 0..10 {
                wait(cycle * 120000 + 50000 + i * 900);
                if test_proxy.send_event(Action::Stress(cycle,i,false)).is_err(){return}
            }
        }
        wait(600000);
        let _ = test_proxy.send_event(Action::EndStress);
    });
"""
HANDLER = r"""
            Event::UserEvent(Action::Stress(cycle,i,open))=>{
                use std::io::Write;
                let action=if open {
                    Action::Open(format!("http://127.0.0.1:PORT/BUILD/{cycle}/{i}"))
                }else{Action::Command(CLOSE)};
                let result=browser.handle(&window,action);
                let mut log=std::fs::OpenOptions::new().create(true).append(true).open("tabs.csv").unwrap();
                writeln!(log,"{cycle},{i},{open},{},{}",browser.tabs.len(),result.is_ok()).unwrap();
                result
            }
            Event::UserEvent(Action::EndStress)=>{
                assert_eq!(browser.tabs.len(),1);
                browser.tabs.clear();
                browser.books.finish();
                std::fs::write("done","ok").unwrap();
                *flow=ControlFlow::Exit;
                return;
            }
"""

class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path == "/favicon.ico":
            self.send_response(204)
            self.end_headers()
            return
        if self.path.startswith("/ads/"):
            with (OUT / "unexpected-ads.txt").open("a") as out:
                print(self.path,file=out)
        else:
            with (OUT / "requests.txt").open("a") as out:
                print(self.path,file=out)
        body = b'<!doctype html><title>Lux fixture</title><body style="background:#181818"><img src="/ads/banners/test.png">' + b"<p>Local tab retention test</p>" * 150
        self.send_response(200)
        self.send_header("Content-Type","text/html")
        self.send_header("Content-Length",str(len(body)))
        self.send_header("Cache-Control","no-store")
        self.end_headers()
        self.wfile.write(body)

def build(label, port):
    folder=OUT / label
    folder.mkdir()
    if label=="before":
        archive=OUT/"base.zip"
        sp.run(["git","archive","--format=zip","-o",archive,BASE,"Cargo.toml","Cargo.lock","crates"],cwd=ROOT,check=True)
        with ZipFile(archive) as z:
            z.extractall(folder)
        close='format!("close {}",10-i)'
    else:
        for name in ["Cargo.toml","Cargo.lock"]:
            shutil.copy(ROOT/name,folder/name)
        shutil.copytree(ROOT/"crates",folder/"crates")
        close='Command::Close((10-i) as usize)'
    main=folder/"crates/desktop/src/main.rs"
    text=main.read_text(encoding="utf-8")
    def insert(old,new):
        nonlocal text
        assert text.count(old)==1,old
        text=text.replace(old,new)
    insert('enum Action {','enum Action {\n    Stress(u64,u64,bool), EndStress,')
    insert('.with_title("Lux")','.with_title("Lux stress").with_visible(false)')
    insert('if ready && let Some(message)', 'if ready {std::fs::write("ready","ok").unwrap();} if ready && let Some(message)')
    insert('    events.run(move',DRIVER+'    events.run(move')
    insert('        let result = match event {','        let result = match event {' + HANDLER.replace("PORT",str(port)).replace("BUILD",label).replace("CLOSE",close))
    if label=="after":
        insert('        let cmd = match action {','        let cmd = match action { Action::Stress(..)|Action::EndStress=>unreachable!(),')
    else:
        insert('        match action {','        match action { Action::Stress(..)|Action::EndStress=>unreachable!(),')
    main.write_text(text,encoding="utf-8")
    target=ROOT/"target"/"stress-build"
    sp.run(["cargo","build","--locked","--release","--target-dir",target,"-q"],cwd=folder,check=True)
    shutil.copy(target/"release/lux.exe",folder/"luxbench.exe")
    return folder

with ThreadingHTTPServer(("127.0.0.1",0), Fixture) as server:
    threading.Thread(target=server.serve_forever,daemon=True).start()
    folders=[build(name,server.server_port) for name in ("before","after")]
    processes={}
    try:
        for folder in folders:
            proc=sp.Popen([folder/"luxbench.exe"],cwd=folder,env={**os.environ,"LOCALAPPDATA":str(folder/"profile")},stderr=(folder/"stderr.log").open("w"))
            processes[folder.name]=proc
        (OUT/"pids.json").write_text(json.dumps({k:p.pid for k,p in processes.items()}))
        for _ in range(60):
            if all((d/"ready").exists() for d in folders):
                break
            if any(p.poll() is not None for p in processes.values()):
                raise RuntimeError("Premature exit")
            time.sleep(.5)
        else:
            raise RuntimeError("Toolbar handshake timeout")
        print("Both toolbar handshakes accepted. Warming for 60 seconds.",flush=True)
        time.sleep(55)
        sp.run(["pwsh","-NoProfile","-File",ROOT/"profile-lux-ram.ps1","-ProcessName","luxbench","-CsvPath",OUT/"warm.csv"],stdout=sp.DEVNULL,check=True)
        time.sleep(5)
        start=time.monotonic()
        for d in folders:
            (d/"start").touch()
        (OUT/"started.txt").write_text(str(time.time()))
        print("Starting 600 seconds of tab churn.",flush=True)
        with (OUT/"profiler.log").open("w") as log:
            sp.run(["pwsh","-NoProfile","-File",ROOT/"profile-lux-ram.ps1","-ProcessName","luxbench","-LoopSeconds","5","-DurationSeconds","600","-CsvPath",OUT/"ram.csv"],stdout=log,check=True)
        for p in processes.values():
            assert p.wait(timeout=45)==0
        elapsed=time.monotonic()-start
        assert elapsed>=600
        (OUT/"elapsed.txt").write_text(str(elapsed))
        for d in folders:
            assert (d/"done").exists()
            rows=list(csv.reader((d/"tabs.csv").open()))
            assert len(rows)==100 and all(r[4]=="true" and int(r[3])==(2+int(r[1]) if r[2]=="true" else 10-int(r[1])) for r in rows)
            requests=set((OUT/"requests.txt").read_text().splitlines())
            assert all(f"/{d.name}/{cycle}/{i}" in requests for cycle in range(5) for i in range(10))
        print(f"Verified both 50-tab runs over {elapsed:.2f} seconds.",flush=True)
    finally:
        server.shutdown()
        for p in processes.values():
            if p.poll() is None:
                p.terminate()
