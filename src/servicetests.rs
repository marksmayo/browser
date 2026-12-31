//! Service workers and caches as pages use them, with a server on this machine.

use crate::font::Fonts;
use crate::net::Net;
use crate::page::Page;
use crate::tests::{reply, talk};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use url::Url;

struct Tab {
    net: Net,
    fonts: Fonts,
    page: Page,
}

const LOG: &str = "<!DOCTYPE html><title>-</title><script>var log=[];const say=x=>{log.push(x);document.title=log.join('|')};const text=r=>r.text(),no=e=>e.name;\
    const active=async r=>{const w=r.installing||r.waiting||r.active;if(w.state!=='activated')await new Promise(d=>w.addEventListener('statechange',()=>w.state==='activated'&&d()));return r}</script>";

fn js(text: &str) -> String {
    reply("200 OK", "Content-Type: text/javascript\r\n", text)
}

fn html(text: &str) -> String {
    reply("200 OK", "Content-Type: text/html\r\n", text)
}

impl Tab {
    fn at(url: &Url) -> Tab {
        let (mut net, mut fonts) = (Net::default(), Fonts::new());
        let page = Page::load_live(url, &mut net, &mut fonts, 800.0, 600.0);
        Tab { net, fonts, page }
    }

    fn go(&mut self, url: &Url) {
        self.page = Page::load_live(url, &mut self.net, &mut self.fonts, 800.0, 600.0);
    }

    /// Close it: to service workers it is gone.
    fn close(self) {
        crate::service::new_page(&Url::parse("about:blank").unwrap(), None);
    }

    fn title(&self) -> String {
        self.page.dom.find_tag("title").map(|t| self.page.dom.text_content(t)).unwrap_or_default()
    }

    /// Run the body of an async function, and answer with the page's title once that is over.
    fn run(&mut self, code: &str) -> String {
        self.page.js_eval(&format!("log=[];document.title='';(async()=>{{{code}}})().then(()=>say('end'),e=>say('threw '+e+' end'))"), &mut self.net, &mut self.fonts);
        self.until("end")
    }

    fn until(&mut self, what: &str) -> String {
        let t = Instant::now();
        while !self.title().ends_with(what) && t.elapsed() < Duration::from_secs(40) {
            self.page.pump(&mut self.net, &mut self.fonts, 0.0, 800.0, 600.0);
            std::thread::sleep(Duration::from_millis(3));
        }
        self.title()
    }
}

fn join(u: &Url, path: &str) -> Url {
    u.join(path).unwrap()
}

#[test]
fn a_worker_is_installed_and_answers_for_the_network() {
    static ASKED: AtomicU32 = AtomicU32::new(0);
    fn answer(head: &str, path: &str) -> String {
        match path {
            "/app/" => html(LOG),
            "/app/sw.js" => js("importScripts('part.js');const seen=[];\
                self.addEventListener('install',e=>e.waitUntil(caches.open('v1').then(c=>c.addAll(['kept.txt','page.html']))));\
                self.addEventListener('activate',e=>e.waitUntil(clients.claim()));\
                self.addEventListener('message',e=>e.source.postMessage([e.data,seen.join(),part,self.registration.scope.replace(/.*:\\d+/,'')]));\
                self.addEventListener('fetch',e=>{const u=new URL(e.request.url);seen.push(u.pathname.slice(5)+' '+e.request.mode+' '+e.request.destination);\
                if(u.pathname==='/app/made')e.respondWith(new Response('made '+e.request.method+' '+e.request.headers.get('x-a'),{status:201,statusText:'Fine',headers:{'x-b':'c'}}));\
                else if(u.pathname==='/app/later')e.respondWith(e.request.text().then(t=>new Response('got '+t)));\
                else if(u.pathname==='/app/fails')e.respondWith(Promise.reject(new Error('no')));\
                else if(u.pathname==='/app/error')e.respondWith(Response.error());\
                else if(u.pathname==='/app/moved')e.respondWith(Response.redirect('/app/made'));\
                else if(u.pathname==='/app/kept.txt'||u.pathname==='/app/page.html')e.respondWith(caches.match(e.request))})"),
            "/app/part.js" => js("var part='part'"),
            "/app/kept.txt" => {
                ASKED.fetch_add(1, Ordering::Relaxed);
                reply("200 OK", "Content-Type: text/plain\r\n", "kept")
            }
            "/app/page.html" => html(&format!("{LOG}<p>from the cache<script src=/app/part.js></script>")),
            "/plain.txt" => reply("200 OK", "Content-Type: text/plain\r\n", if head.to_ascii_lowercase().contains("service-worker:") { "asked as a worker" } else { "plain" }),
            _ => reply("404 Not Found", "", "nothing"),
        }
    }
    let url = join(&talk(answer), "/app/");
    let mut t = Tab::at(&url);
    let out = t.run("say(String(navigator.serviceWorker.controller));const r=await navigator.serviceWorker.register('sw.js');say(r.scope.replace(/.*:\\d+/,'')+r.installing.state);\
        const changed=new Promise(d=>navigator.serviceWorker.oncontrollerchange=d);await active(r);await changed;say(navigator.serviceWorker.controller.scriptURL.replace(/.*:\\d+/,''));\
        say((await navigator.serviceWorker.ready)===r);say((await navigator.serviceWorker.getRegistration('/app/x/y'))===r);say(String(await navigator.serviceWorker.getRegistration('/')));");
    assert_eq!(out, "null|/app/installing|/app/sw.js|true|true|undefined|end");
    let out = t.run("const r=await fetch('made',{headers:{'x-a':'1'}});say([r.status,r.statusText,r.type,r.headers.get('x-b'),await r.text(),r.url.replace(/.*:\\d+/,'')].join());\
        say(await fetch('later',{method:'POST',body:'abc'}).then(text));say(await fetch('fails').catch(no));say(await fetch('error').catch(no));\
        const m=await fetch('moved');say([m.redirected,await m.text()].join());say((await fetch('missing')).status);say(await fetch('/plain.txt').then(text));\
        say(await fetch('kept.txt').then(text));const x=new XMLHttpRequest;x.open('GET','kept.txt',false);x.send();say(x.responseText);\
        navigator.serviceWorker.onmessage=e=>say(JSON.stringify(e.data));navigator.serviceWorker.controller.postMessage({a:1});await new Promise(d=>navigator.serviceWorker.addEventListener('message',d));");
    assert_eq!(
        out,
        "201,Fine,default,c,made GET 1,/app/made|got abc|TypeError|TypeError|true,made GET null|404|plain|kept|kept|[{\"a\":1},\"made cors ,later cors ,fails cors ,error cors ,moved cors ,made cors ,missing cors ,n.txt cors ,kept.txt cors ,kept.txt cors \",\"part\",\"/app/\"]|end"
    );
    // It was fetched once, to be kept.
    assert_eq!(ASKED.load(Ordering::Relaxed), 1);
    // A page is answered for too, and so is what is in it: with its frames.
    t.go(&join(&url, "page.html"));
    assert!(t.page.dom.text_content(0).contains("from the cache"));
    let out = t.run("const seen=()=>new Promise(d=>{navigator.serviceWorker.onmessage=e=>d(e.data[1].split(',').slice(10).join());navigator.serviceWorker.controller.postMessage(0)});say(await seen());\
        const f=document.createElement('iframe');f.src='page.html#x';await new Promise(d=>{f.onload=d;document.body.append(f)});say(f.contentDocument.body.textContent.slice(0,14));say(f.contentWindow.navigator.serviceWorker.controller!==null);\
        say(f.contentWindow.navigator.serviceWorker!==navigator.serviceWorker);say((await seen()).split(',').slice(2).join())");
    assert_eq!(out, "page.html navigate document,part.js no-cors script|from the cache|true|true|page.html navigate iframe,part.js no-cors script|end");
    let out = t.run("const r=await navigator.serviceWorker.getRegistration();say(await r.unregister());say(String(await navigator.serviceWorker.getRegistration()));say(await fetch('kept.txt').then(text));say(await r.unregister())");
    // For the page that uses it, it goes on.
    assert_eq!(out, "true|undefined|kept|false|end");
    t.go(&url);
    let out = t.run("say(String(navigator.serviceWorker.controller));say((await fetch('made')).status);say((await caches.keys()).join())");
    assert_eq!(out, "null|404|v1|end");
}

#[test]
fn the_checks_of_the_specification_hold() {
    fn answer(head: &str, path: &str) -> String {
        match path {
            "/a/" | "/" => html(LOG),
            "/a/wide.js" => reply("200 OK", "Content-Type: text/javascript\r\nService-Worker-Allowed: /\r\n", ""),
            "/a/ok.js" => js(""),
            "/a/text.js" => reply("200 OK", "Content-Type: text/plain\r\n", ""),
            "/a/broken.js" => js("syntax error here"),
            "/a/throws.js" => js("throw new Error('x')"),
            "/a/refuses.js" => js("addEventListener('install',e=>e.waitUntil(Promise.reject()))"),
            "/a/sent.js" => reply("302 Found", "Location: /a/ok.js\r\n", ""),
            "/a/told.js" if head.to_ascii_lowercase().contains("service-worker: script") => js(""),
            _ => reply("404 Not Found", "", ""),
        }
    }
    let base = talk(answer);
    let other = talk(answer);
    let mut t = Tab::at(&join(&base, "/a/"));
    let out = t.run(&format!("const go=(s,o)=>navigator.serviceWorker.register(s,o).then(r=>r.scope.replace(/.*:\\d+/,''),no);say(await go('ok.js',{{scope:'/'}}));say(await go('wide.js',{{scope:'/'}}));say(await go('{other}a/ok.js'));say(await go('ok.js',{{scope:'{other}'}}));\
        for(const s of ['text.js','broken.js','throws.js','none.js','sent.js','told.js','data:text/javascript,','a%2fok.js'])say(await go(s,{{scope:'/a/'+s.length+'/'}}));\
        const r=await navigator.serviceWorker.register('refuses.js',{{scope:'/a/r/'}});const w=r.installing;await new Promise(d=>w.onstatechange=d);say(w.state+(await navigator.serviceWorker.getRegistration('/a/r/')).scope.replace(/.*:\\d+/,''))"));
    assert_eq!(out, "SecurityError|/|SecurityError|SecurityError|SecurityError|TypeError|TypeError|TypeError|SecurityError|/a/7/|TypeError|TypeError|redundant/|end");
    // Another origin knows nothing of it.
    assert_eq!(t.run("say((await navigator.serviceWorker.getRegistrations()).length)"), "2|end");
    let mut u = Tab::at(&join(&other, "/a/"));
    assert_eq!(u.run("say((await navigator.serviceWorker.getRegistrations()).length);say((await caches.keys()).length)"), "0|0|end");
    // Over plain http there are none, nor caches; the machine itself is trusted.
    let safe = |u: &str| crate::service::secure(&Url::parse(u).unwrap());
    assert!(safe("https://a.example/") && safe("http://localhost:1/") && safe("http://127.0.0.1/") && safe("http://[::1]/") && !safe("http://a.example/") && !safe("http://localhost.example/") && !safe("file:///C:/a.html"));
    let mut plain = Tab { net: Net::default(), fonts: Fonts::new(), page: Page::build(&Url::parse("http://site.example/").unwrap(), LOG, &mut Net::default(), &mut Fonts::new(), 800.0, 600.0, true) };
    assert_eq!(plain.run("say('serviceWorker' in navigator);say('caches' in window)"), "false|false|end");
    // In a page of another site, what a frame keeps is kept apart from what it keeps by itself.
    let (own, top) = (Url::parse("https://a.example/").unwrap(), Url::parse("https://b.example/").unwrap());
    assert_ne!(crate::service::key(&own, None), crate::service::key(&own, Some(&top)));
    assert_eq!(crate::service::key(&own, None), crate::service::key(&own, Some(&Url::parse("https://www.a.example/x").unwrap())));
}

#[test]
fn what_other_origins_answer_stays_hidden() {
    fn answer(_: &str, path: &str) -> String {
        match path {
            "/" => html(LOG),
            "/sw.js" => js("addEventListener('install',e=>skipWaiting());addEventListener('activate',e=>e.waitUntil(clients.claim()));\
                addEventListener('fetch',e=>{const o=new URL(e.request.url).searchParams.get('far');if(o)e.respondWith(fetch(o,{mode:'no-cors'}).then(r=>new URL(e.request.url).searchParams.has('forge')?(r._type='default',r._hidden=r._hidden,r):r))})"),
            "/secret" => reply("200 OK", "Content-Type: text/plain\r\nX-Secret: s\r\n", "secret"),
            "/s.js" => js("var ran='ran'"),
            _ => reply("404 Not Found", "", ""),
        }
    }
    let (url, other) = (talk(answer), talk(answer));
    let mut t = Tab::at(&url);
    let out = t.run(&format!("const far='{other}secret';const show=async r=>say([r.type,r.status,r.url,[...r.headers].length,await r.text()].join());\
        const r=await fetch(far,{{mode:'no-cors'}});await show(r);const c=await caches.open('x');await c.put('/kept',await fetch(far,{{mode:'no-cors'}}));await show(await c.match('/kept'));\
        for(let i=0;i<60;i++){{const s=new Response('');s._hidden=i;s._type='default';await c.put('/try'+i,s).then(async()=>{{const g=await(await c.match('/try'+i)).text();if(g)say(g)}},()=>{{}})}}\
        say(await fetch(far).then(text,no));await active(await navigator.serviceWorker.register('sw.js'));await navigator.serviceWorker.ready;while(!navigator.serviceWorker.controller)await new Promise(d=>setTimeout(d,5));\
        const via='/x?far='+encodeURIComponent(far);await show(await fetch(via,{{mode:'no-cors'}}));say(await fetch(via).then(text,no));say(await fetch(via+'&forge=1').then(text,no));\
        const s=document.createElement('script');s.src='/x?far='+encodeURIComponent('{other}s.js');await new Promise(d=>{{s.onload=d;s.onerror=d;document.head.append(s)}});say(window.ran)"));
    assert_eq!(out, "opaque,0,,0,|opaque,0,,0,|TypeError|opaque,0,,0,|TypeError|TypeError|ran|end");
}

#[test]
fn a_page_loads_whatever_its_worker_does() {
    fn answer(_: &str, path: &str) -> String {
        match path {
            "/hang/" | "/throw/" | "/never/" | "/fall/" => html(&format!("{LOG}<p>from the network")),
            "/hang/sw.js" => js("addEventListener('activate',e=>e.waitUntil(clients.claim()));addEventListener('fetch',e=>{for(;;);})"),
            "/throw/sw.js" => js("addEventListener('activate',e=>e.waitUntil(clients.claim()));addEventListener('fetch',e=>{throw new Error('x')})"),
            "/fall/sw.js" => js("addEventListener('activate',e=>e.waitUntil(clients.claim()));addEventListener('fetch',e=>{e.waitUntil(new Promise(()=>{}))})"),
            _ => reply("200 OK", "Content-Type: text/plain\r\n", "there"),
        }
    }
    let url = talk(answer);
    for (path, most) in [("/hang/", 20), ("/throw/", 5), ("/fall/", 5)] {
        let mut t = Tab::at(&join(&url, path));
        assert_eq!(t.run("await active(await navigator.serviceWorker.register('sw.js'));say('on')"), "on|end");
        let began = Instant::now();
        t.go(&join(&url, path));
        assert!(t.page.dom.text_content(0).contains("from the network"), "{path}");
        assert_eq!(t.run("say(await fetch('x').then(text,no))"), "there|end", "{path}");
        assert!(began.elapsed() < Duration::from_secs(most), "{path} took {:?}", began.elapsed());
    }
}

#[test]
fn a_new_worker_waits_for_the_old_one() {
    static TURN: AtomicU32 = AtomicU32::new(1);
    fn answer(_: &str, path: &str) -> String {
        match path {
            "/" => html(LOG),
            "/sw.js" => js("importScripts('v.js');addEventListener('activate',e=>e.waitUntil(clients.claim()));addEventListener('message',e=>{if(e.data==='skip')skipWaiting();else e.source.postMessage(v)});addEventListener('fetch',e=>{if(e.request.url.endsWith('/v'))e.respondWith(new Response('v'+v))})"),
            "/v.js" => js(&format!("var v={}", TURN.load(Ordering::Relaxed))),
            _ => reply("404 Not Found", "", ""),
        }
    }
    let url = talk(answer);
    let mut t = Tab::at(&url);
    let first = t.run("window.r=await active(await navigator.serviceWorker.register('sw.js'));r.onupdatefound=()=>say('found '+r.installing.state);while(!navigator.serviceWorker.controller)await new Promise(d=>setTimeout(d,5));say(await fetch('/v').then(text));await r.update();say(String(r.installing||r.waiting))");
    assert_eq!(first, "v1|null|end");
    // A script it brings in is another: that makes it a new worker.
    TURN.store(2, Ordering::Relaxed);
    let out = t.run("window.old=r.active;await r.update();const n=r.installing;await new Promise(d=>n.addEventListener('statechange',()=>n.state==='installed'&&d()));say([r.waiting===n,r.active===old,await fetch('/v').then(text)].join())");
    assert_eq!(out, "found installing|true,true,v1|end");
    let out = t.run("const n=r.waiting,c=new Promise(d=>navigator.serviceWorker.oncontrollerchange=d);n.postMessage('skip');await c;await active(r);say([r.active===n,old.state,n.state,navigator.serviceWorker.controller===n,await fetch('/v').then(text)].join())");
    assert_eq!(out, "true,redundant,activated,true,v2|end");
    // Without being told to, it takes over when the last page has gone.
    TURN.store(3, Ordering::Relaxed);
    let out = t.run("await r.update();const n=r.installing;await new Promise(d=>n.addEventListener('statechange',()=>n.state==='installed'&&d()));say(await fetch('/v').then(text))");
    assert_eq!(out, "v2|end".replace("v2", "found installing|v2"));
    t.close();
    let mut t = Tab::at(&url);
    assert_eq!(t.run("say(await fetch('/v').then(text))"), "v3|end");
}

#[test]
fn registrations_and_caches_last() {
    static UP: AtomicU32 = AtomicU32::new(1);
    fn answer(_: &str, path: &str) -> String {
        if UP.load(Ordering::Relaxed) == 0 {
            return String::new();
        }
        match path {
            "/" => html(LOG),
            "/sw.js" => js("importScripts('more.js');addEventListener('install',e=>e.waitUntil(caches.open('c').then(c=>c.put('/',new Response(page,{headers:{'content-type':'text/html'}})))));addEventListener('fetch',e=>e.respondWith(caches.match(e.request).then(r=>r||fetch(e.request))))"),
            "/more.js" => js(&format!("var page={}", serde_json::json!(format!("{LOG}<p>works offline")))),
            _ => reply("404 Not Found", "", ""),
        }
    }
    let url = talk(answer);
    let origin = url.origin().ascii_serialization();
    let dir = std::env::temp_dir().join(format!("swish-service-{}", std::process::id()));
    crate::service::TEST_HOME.lock().unwrap().push((origin.clone(), dir.clone()));
    let mut t = Tab::at(&url);
    assert_eq!(t.run("await active(await navigator.serviceWorker.register('/sw.js'));const e=await navigator.storage.estimate();say([e.usage>200,e.quota>e.usage].join())"), "true,true|end");
    t.close();
    // As if the browser had been closed, and the network had gone.
    crate::service::forget(&origin);
    crate::hoard::forget(&origin);
    UP.store(0, Ordering::Relaxed);
    let mut t = Tab::at(&url);
    assert!(t.page.dom.text_content(0).contains("works offline"));
    assert_eq!(t.run("say(navigator.serviceWorker.controller.state);say(await fetch('/x').then(text,no));say((await caches.keys()).join());const r=await navigator.serviceWorker.ready;say(await r.unregister());say(await caches.delete('c'))"), "activated|TypeError|c|true|true|end");
    t.close();
    // Nothing is left behind, once the worker has ended.
    let left = || crate::service::kept(&origin) || std::fs::read_dir(dir.join("caches")).map_or(0, |d| d.count()) != 0;
    let began = Instant::now();
    while left() && began.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!left());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_cache_does_as_the_specification_says() {
    fn answer(head: &str, path: &str) -> String {
        match path.split('?').next().unwrap() {
            "/" => html(LOG),
            "/vary" => reply("200 OK", "Content-Type: text/plain\r\nVary: X-Lang\r\n", head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("x-lang: ").map(str::to_string)).unwrap_or_default().as_str()),
            "/star" => reply("200 OK", "Vary: *\r\n", ""),
            "/part" => reply("206 Partial Content", "", "x"),
            "/no" => reply("404 Not Found", "", ""),
            _ => reply("200 OK", "Content-Type: text/plain\r\n", path),
        }
    }
    let mut t = Tab::at(&talk(answer));
    let out = t.run("const c=await caches.open('a'),url=r=>new URL(r.url).pathname+new URL(r.url).search;await c.addAll(['/1','/2?q=1']);say((await c.keys()).map(url).join());say((await c.match('/1')).url.replace(/.*:\\d+/,'')+await(await c.match('/1')).text());\
        say([await c.match('/2'),(await c.match('/2',{ignoreSearch:true})).status,await caches.match('/9'),(await caches.match('/1',{cacheName:'a'})).ok,await caches.match('/1',{cacheName:'b'})].map(String).join());\
        await c.put(new Request('/vary',{headers:{'x-lang':'mi'}}),await fetch('/vary',{headers:{'x-lang':'mi'}}));say([await c.match('/vary'),await(await c.match(new Request('/vary',{headers:{'x-lang':'mi'}}))).text(),(await c.match('/vary',{ignoreVary:true})).status].map(String).join());\
        for(const f of [()=>c.add('/no'),()=>c.add('/star'),()=>c.add('/part'),()=>c.addAll(['/1','/1']),()=>c.put('data:,x',new Response),()=>c.put(new Request('/1',{method:'POST'}),new Response)])say(await f().then(()=>'fine',no));\
        const r=new Response('body');await c.put('/own',r);say([r.bodyUsed,await c.put('/own',r).catch(no),(await c.matchAll()).length].join());say([await c.delete('/1'),await c.delete('/1'),await c.match(new Request('/own',{method:'HEAD'}))].map(String).join());\
        const d=await caches.open('b');say([await caches.has('b'),(await caches.keys()).join('+'),await caches.delete('b'),await caches.has('b')].join());await d.put('/z',new Response('z'));say(await(await d.match('/z')).text())");
    assert_eq!(out, "/1,/2?q=1|/1/1|undefined,200,undefined,true,undefined|undefined,mi,200|TypeError|TypeError|TypeError|InvalidStateError|TypeError|TypeError|true,TypeError,4|true,false,undefined|true,a+b,true,false|z|end");
}

#[test]
fn policies_and_frames_held_apart() {
    fn answer(_: &str, path: &str) -> String {
        match path {
            "/" => html(LOG),
            "/sw.js" => reply(
                "200 OK",
                "Content-Type: text/javascript\r\nContent-Security-Policy: script-src 'self'; connect-src 'none'\r\n",
                "let code='runs';try{eval('1')}catch(e){code=e.name}\
                addEventListener('activate',e=>e.waitUntil(clients.claim()));\
                addEventListener('fetch',e=>{const p=new URL(e.request.url).pathname;if(p==='/code')e.respondWith(new Response(code));if(p==='/net')e.respondWith(fetch('/there').then(()=>new Response('fetched'),e=>new Response(e.name)))})",
            ),
            "/there" => reply("200 OK", "Content-Type: text/plain\r\n", "there"),
            _ => html("in a frame"),
        }
    }
    let url = talk(answer);
    let mut t = Tab::at(&url);
    // The worker is held to the policy its script came with; the page has none.
    let out = t.run("await active(await navigator.serviceWorker.register('sw.js'));while(!navigator.serviceWorker.controller)await new Promise(d=>setTimeout(d,5));for(const p of ['/code','/net','/there'])say(await fetch(p).then(text))");
    assert_eq!(out, "EvalError|TypeError|there|end");
    // A frame that is held apart from its origin has none of what that keeps.
    let out = t.run("for(const box of [null,'allow-scripts allow-same-origin','allow-scripts']){const f=document.createElement('iframe');if(box!==null)f.setAttribute('sandbox',box);f.src='/x';await new Promise(d=>{f.onload=d;document.body.append(f)});\
        const w=f.contentWindow;if(w)say(await w.fetch('/code').then(text)==='EvalError'?'served':'not');for(const get of [()=>w&&w.navigator.serviceWorker,()=>w&&w.caches.keys()])try{say(await get()?'there':'none')}catch(e){say(e.name)}}");
    assert_eq!(out, "served|there|there|served|there|there|not|SecurityError|SecurityError|end");
}
