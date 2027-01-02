//! What frames are denied: each denial is tried. Chrome was asked the same things first, and answers so,
//! but for what is said of storage, which is kept apart here as in Firefox and Safari.

use super::tests::{live, pass};
use crate::apart::tests::{html, serve};
use crate::interact::tests::Hands;
use std::sync::{Arc, Mutex};
use url::Url;

/// A page that keeps what it is sent, and an element `f` of it: a frame, of 200 by 100 at its corner.
pub(super) fn page(frames: &str, script: &str) -> String {
    html("", &format!("<!DOCTYPE html><body style='margin:0'><style>iframe{{border:0;display:block;width:200px;height:100px}}</style>{frames}<script>var log=[],heard=[];addEventListener('message',e=>{{heard.push(e);log.push(e.origin.replace(/http:.*/,o=>o===origin?'own':'far')+' '+e.data)}});{script}</script>"))
}

/// Let time pass until a script's expression is `wanted`, and compare.
pub(super) fn comes(h: &mut Hands, code: &str, wanted: &str) {
    for _ in 0..200 {
        if h.eval(code) == wanted {
            return;
        }
        pass(h);
    }
    assert_eq!(h.eval(code), wanted, "{code}");
}

/// The same server by another name, which is another site's.
pub(super) fn elsewhere(url: &Url) -> String {
    format!("http://localhost:{}", url.port().unwrap())
}

const TRY: &str = "<script>const t=(n,f)=>{try{return n+'='+f()}catch(e){return n+'!'+e.name}};
function all(){return [t('o',()=>self.origin),t('ls',()=>localStorage.length>=0),t('ss',()=>sessionStorage.length>=0),t('ck',()=>document.cookie.length>=0),t('sck',()=>{document.cookie='a=b';return 1}),t('db',()=>!!indexedDB.open('x')),
t('up',()=>!!parent.document),t('el',()=>frameElement===null),t('dom',()=>document.domain),t('sdom',()=>{document.domain=document.domain;return 1}),t('sw',()=>!!navigator.serviceWorker),t('blob',()=>URL.createObjectURL(new Blob(['x'])).split('/')[0])].join(' ')}
parent.postMessage(window.N+': '+all(),'*')</script>";
const NONE: &str = "o=null ls!SecurityError ss!SecurityError ck!SecurityError sck!SecurityError db!SecurityError up!SecurityError el=true dom= sdom!SecurityError sw!SecurityError blob=blob:null";

#[test]
fn what_is_held_apart_from_its_origin_is_of_none() {
    let _alone = crate::cookies::alone();
    let url = serve(|_, path| {
        let (path, more) = path.split_once('?').unwrap_or((path, ""));
        let tries = format!("<!DOCTYPE html><script>window.N='{more}'</script>{TRY}");
        match path {
            "/try" => html("", &tries),
            "/csp" => html("Content-Security-Policy: sandbox allow-scripts\r\n", &tries),
            // What is in a sandbox is in it with all that is in itself.
            "/nest" => html("", &format!("<!DOCTYPE html><script>addEventListener('message',e=>parent.postMessage(e.data,'*'))</script><iframe srcdoc=\"<script>window.N='nested'</script>{}\"></iframe>", TRY.replace('"', "&quot;"))),
            _ => page("", &format!("const TRY=`{}`,A='sandbox=allow-scripts';
function add(attrs,set){{const d=document.createElement('div');d.innerHTML='<iframe '+attrs+'></iframe>';const f=d.firstChild;if(set)set(f);document.body.append(f);return f}}
const own=(n)=>'<script>window.N=\"'+n+'\"<\\/script>'+TRY;
add(A+' src=/try?own');add(A+' src=//localhost:'+location.port+'/try?far');add(A,f=>f.srcdoc=own('srcdoc'));add('',f=>f.src='data:text/html,'+encodeURIComponent(own('data')));
add(A,f=>f.src=URL.createObjectURL(new Blob([own('blob')],{{type:'text/html'}})));add('src=/csp?csp');add(A+' src=/nest');var plain=add('src=/try?plain');
function st(){{return log.sort().join('\\n')}}", TRY.replace("</script>", "<\\/script>"))),
        }
    });
    let mut h = live(&url);
    let wanted = format!(
        "null blob: {NONE}\nnull csp: {NONE}\nnull data: {NONE}\nnull far: {NONE}\nnull nested: {NONE}\nnull own: {NONE}\nnull srcdoc: {NONE}\nown plain: o={} ls=true ss=true ck=true sck=1 db=true up=true el=false dom=127.0.0.1 sdom=1 sw=true blob=blob:http:",
        crate::js::origin_text(&url)
    );
    comes(&mut h, "st()", &wanted);
    // Nor can the page look into them.
    assert_eq!(h.eval("[...document.querySelectorAll('iframe')].map(f=>f.contentDocument===null).join()"), "true,true,true,true,true,true,true,false");
}

#[test]
fn what_has_no_origin_asks_as_nobody_and_is_told_nothing() {
    let _alone = crate::cookies::alone();
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let note = seen.clone();
    let url = serve(move |head, path| {
        let get = |n: &str| head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix(&format!("{n}: ")).map(|_| l.split_once(": ").unwrap().1.to_string())).unwrap_or_default();
        if path.starts_with("/data") {
            note.lock().unwrap().push(format!("{path} origin={} cookie={} referer={}", get("origin"), get("cookie"), get("referer").starts_with("http")));
        }
        match path {
            "/frame" => html("", "<!DOCTYPE html><script>fetch('/data1').then(()=>parent.postMessage('read','*'),e=>parent.postMessage(e.name,'*')).then(()=>fetch('/data2',{credentials:'include'})).catch(()=>fetch('/data3')).then(r=>r.text()).then(t=>parent.postMessage(t,'*'))</script>"),
            "/data3" => html("Access-Control-Allow-Origin: null\r\n", "let in"),
            "/data1" | "/data2" => html("", "secret"),
            _ => page("<iframe sandbox=allow-scripts src=/frame></iframe>", "document.cookie='who=me'"),
        }
    });
    let mut h = live(&url);
    comes(&mut h, "log.join()", "null TypeError,null let in");
    let seen = seen.lock().unwrap();
    assert!(seen.len() == 3 && seen.iter().all(|s| s.contains("origin=null cookie= ")), "{seen:?}");
}

#[test]
fn a_sandbox_without_scripts_shows_its_document_and_runs_nothing() {
    let url = serve(|_, path| match path {
        "/frame" => html("", "<!DOCTYPE html><body style='margin:0;background:#ff0000' onload='parent.postMessage(\"on\",\"*\")'><script>parent.postMessage('ran','*')</script><a id=l href=\"javascript:parent.postMessage('link','*')\">x</a><iframe srcdoc=\"<script>top.postMessage('inner','*')</script>\"></iframe>"),
        _ => page("<iframe id=a sandbox src=/frame></iframe><iframe id=b sandbox=allow-same-origin src=/frame></iframe><iframe id=c sandbox=allow-same-origin src=\"javascript:parent.postMessage('address','*')\"></iframe>", "a.onload=b.onload=c.onload=e=>log.push('load '+e.target.id)"),
    });
    let mut h = live(&url);
    comes(&mut h, "log.sort().join()", "load a,load b,load c");
    // One that keeps its origin can be looked into, and worked from outside, and still runs nothing of its own.
    h.eval("const d=b.contentDocument;d.getElementById('l').click();const s=d.createElement('script');s.textContent='parent.postMessage(\"put\",\"*\")';d.body.append(s);b.contentWindow.setTimeout('parent.postMessage(\"later\",\"*\")',0);d.body.setAttribute('onclick','parent.postMessage(\"attr\",\"*\")');d.body.click()");
    for _ in 0..6 {
        pass(&mut h);
    }
    assert_eq!(h.eval("log.sort().join()"), "load a,load b,load c");
    for y in [5.0, 105.0] {
        assert!((0..200).any(|_| pixel(&mut h, 100.0, y) == 0xFF0000), "at {y}");
    }
}

pub(super) fn pixel(h: &mut Hands, x: f32, y: f32) -> u32 {
    pass(h);
    let mut canvas = crate::paint::Canvas::new(800, 600);
    h.page.paint(&mut canvas, &mut h.fonts, 0.0, 0.0);
    canvas.px[y as usize * 800 + x as usize] & 0xFF_FFFF
}

#[test]
fn forms_go_only_where_they_may() {
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let note = seen.clone();
    let url = serve(move |head, path| {
        if path.starts_with("/to") {
            note.lock().unwrap().push(format!("{} {path} {}", head.split(' ').next().unwrap(), head.split("\r\n\r\n").nth(1).unwrap_or("")));
            return html("", &format!("<!DOCTYPE html><script>parent.postMessage('there {path}','*')</script>"));
        }
        if let Some(how) = path.strip_prefix("/form?") {
            return html("", &format!("<!DOCTYPE html><form id=f action='/to/{how}' method={} onsubmit='parent.postMessage(\"event\",\"*\")'><input name=q value=1><button id=b>go</button></form><script>b.click();f.submit();parent.postMessage('tried','*')</script>", if how.ends_with("post") { "post" } else { "get" }));
        }
        page(
            "<iframe sandbox=allow-scripts src='/form?1'></iframe><iframe sandbox='allow-scripts allow-same-origin' src='/form?2'></iframe><iframe sandbox='allow-scripts allow-forms' src='/form?3post'></iframe>\
             <iframe sandbox='allow-scripts allow-same-origin allow-forms' src='/form?4post'></iframe><iframe src='/form?5'></iframe>",
            "",
        )
    });
    let mut h = live(&url);
    comes(&mut h, "log.filter(m=>m.includes('there')).sort().join()", "null there /to/3post,own there /to/4post,own there /to/5?q=1");
    assert_eq!(h.eval("log.filter(m=>m.includes('event')).length+' '+log.filter(m=>m.includes('tried')).length"), "3 5");
    // The page itself has gone nowhere.
    assert!(h.page.pending_nav.is_none());
    let mut seen = seen.lock().unwrap().clone();
    seen.sort();
    seen.dedup();
    assert_eq!(seen, ["GET /to/5?q=1 ", "POST /to/3post q=1", "POST /to/4post q=1"]);
}

#[test]
fn a_sandbox_keeps_its_scripts_from_sending_others_elsewhere() {
    let url = serve(|_, path| match path.split('?').next().unwrap() {
        "/try" => html("", "<!DOCTYPE html><iframe id=k src='about:blank'></iframe><script>const t=(n,f)=>{try{f();return n+' ok'}catch(e){return n+' '+e.name}};
onload=()=>{const a=top.location.assign.bind(top.location);const r=[t('sibling',()=>{parent.other.location='/blank?'+location.search.slice(1)}),t('own child',()=>{k.contentWindow.location='/blank'}),t('self',()=>{location.hash='x'}),t('top',()=>{top.location.href='/gone'}),t('replace',()=>top.location.replace('/gone')),t('reload',()=>top.location.reload()),t('assign',()=>top.location.assign('/gone'))];parent.postMessage(location.search+' '+r.join(),'*')}</script>"),
        "/blank" => html("", "<!DOCTYPE html>blank"),
        "/frame1" => page("<iframe name=other src='/blank'></iframe><iframe sandbox='allow-scripts allow-same-origin' src='/try?shut'></iframe>", ""),
        "/frame2" => page("<iframe name=other src='/blank'></iframe><iframe sandbox='allow-scripts allow-same-origin allow-top-navigation' src='/try?top'></iframe>", ""),
        _ => page("<iframe name=other src='/blank'></iframe><iframe src='/try?free'></iframe>", ""),
    });
    let mut h = live(&url.join("/frame1").unwrap());
    comes(&mut h, "log.join()", "own ?shut sibling SecurityError,own child ok,self ok,top SecurityError,replace SecurityError,reload SecurityError,assign SecurityError");
    assert!(h.page.pending_nav.is_none());
    // A link says it by its target, and has the same answer.
    h.eval("const d=document.querySelectorAll('iframe')[1].contentDocument;for(const t of['_top','_parent','other','_blank']){const a=d.createElement('a');a.href='/gone';a.target=t;d.body.append(a);a.click()}");
    for _ in 0..6 {
        pass(&mut h);
    }
    assert!(h.page.pending_nav.is_none() && crate::places::pages::opened().is_empty());
    assert_eq!(h.eval("document.querySelector('iframe').contentWindow.location.pathname"), "/blank");
    let mut h = live(&url.join("/frame2").unwrap());
    comes(&mut h, "log.join()", "own ?top sibling SecurityError,own child ok,self ok,top ok,replace ok,reload ok,assign ok");
    assert_eq!(h.page.pending_nav.take().unwrap().0.path(), "/gone");
    let mut h = live(&url);
    comes(&mut h, "log.join()", "own ?free sibling ok,own child ok,self ok,top ok,replace ok,reload ok,assign ok");
    comes(&mut h, "document.querySelector('iframe').contentWindow.location.search", "?free");
}

#[test]
fn a_page_may_put_itself_in_a_sandbox() {
    let url = serve(|_, _| html("Content-Security-Policy: sandbox allow-scripts\r\n", "<!DOCTYPE html><title>t</title><form id=f action=/x></form><script>const t=(f)=>{try{return f()}catch(e){return e.name}};var r=[origin,t(()=>localStorage.length),t(()=>document.cookie),confirm('x'),location.origin===origin].join();f.submit()</script>"));
    let mut h = live(&url);
    assert_eq!(h.eval("r"), "null,SecurityError,SecurityError,false,false");
    assert!(h.page.pending_nav.is_none());
    let url = serve(|_, _| html("Content-Security-Policy: sandbox\r\n", "<!DOCTYPE html><title>t</title><script>document.title='ran'</script>"));
    assert_eq!(live(&url).page.title, "t");
}

#[test]
fn what_no_server_sent_is_held_to_what_its_maker_is() {
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let note = asked.clone();
    let url = serve(move |_, path| {
        if path.starts_with("/img") {
            note.lock().unwrap().push(path.to_string());
        }
        // Only scripts that stand in the page, and no pictures.
        html("Content-Security-Policy: img-src 'none'; frame-src * data: blob:\r\n", "<!DOCTYPE html><body><script>var log=[];onmessage=e=>log.push(e.data);
const what=(n)=>'<img src=\"'+location.origin+'/img?'+n+'\"><script>document.querySelector(\"img\").onerror=()=>parent.postMessage(\"'+n+' refused\",\"*\")<\\/script>';
for(const [n,s] of [['srcdoc',f=>{f.sandbox='allow-scripts';f.srcdoc=what('srcdoc')}],['data',f=>{f.src='data:text/html,'+encodeURIComponent(what('data'))}],['blob',f=>{f.sandbox='allow-scripts';f.src=URL.createObjectURL(new Blob([what('blob')],{type:'text/html'}))}]]){const f=document.createElement('iframe');s(f);document.body.append(f)}</script>")
    });
    let mut h = live(&url);
    comes(&mut h, "log.sort().join()", "blob refused,data refused,srcdoc refused");
    assert!(asked.lock().unwrap().is_empty());
}

#[test]
fn a_frame_that_goes_elsewhere_is_judged_anew() {
    let url = serve(|_, path| match path.split('?').next().unwrap() {
        "/say" => html("", "<!DOCTYPE html><script>parent.postMessage(location.search+' '+(()=>{try{return !!parent.document.body}catch(e){return e.name}})(),'*')</script>"),
        // It sends itself from site to site.
        "/go" => html("", &format!("<!DOCTYPE html><script>location='http://'+(location.hostname==='localhost'?'127.0.0.1':'localhost')+':'+location.port+'/say'+location.search</script>")),
        _ => page("<iframe id=a src='/go?out'></iframe><iframe id=b sandbox=allow-scripts src='/say?first'></iframe>", "a.src='//localhost:'+location.port+'/go?home'"),
    });
    let mut h = live(&url);
    comes(&mut h, "log.sort().join()", "null ?first SecurityError,own ?home true");
    // To one of the page's own again: it is in the same world as the page. In a sandbox it is not, wherever it goes.
    assert_eq!(h.eval("a.contentDocument!==null&&b.contentDocument===null"), "true");
    h.eval("log=[];a.contentWindow.location='/go?out';b.contentWindow.location='/say?second';b.contentWindow.postMessage('x','*')");
    comes(&mut h, "log.sort().join()", "far ?out SecurityError,null ?second SecurityError");
    // Code in an address is not for it, and its sandbox is what the element says when it goes.
    h.eval("log=[];b.contentWindow.location=\"javascript:parent.postMessage('no','*')\";b.sandbox='allow-scripts allow-same-origin';b.contentWindow.location='/say?third'");
    comes(&mut h, "log.join()", "own ?third true");
    h.eval("log=[];b.sandbox='allow-scripts';b.srcdoc='<script>parent.postMessage(origin,\"*\")</script>'");
    comes(&mut h, "log.join()", "null null");
}

#[test]
fn a_message_says_who_sent_it_and_goes_to_whom_it_is_for() {
    let url = serve(|_, path| match path {
        "/inner" => html("", "<!DOCTYPE html><script>onmessage=e=>{if(e.data==='ask')e.source.postMessage('answer','*')};parent.postMessage('hello','*');parent.postMessage('own','/');parent.postMessage('lost','http://localhost:1');parent.postMessage('self',location.origin)</script>"),
        "/boxed" => html("", "<!DOCTYPE html><script>addEventListener('message',e=>parent.postMessage('got '+e.data,'*'));parent.postMessage('hi','*');</script>"),
        _ => page("<iframe id=a src=/inner></iframe><iframe id=b sandbox=allow-scripts src=/boxed></iframe>", ""),
    });
    let mut h = live(&url);
    comes(&mut h, "log.sort().join()", "null hi,own hello,own own,own self");
    assert_eq!(h.eval("heard.map(e=>e.data+' '+(e.source===a.contentWindow)+' '+(e.source===b.contentWindow)).sort().join()"), "hello true false,hi false true,own true false,self true false");
    h.eval("log=[];a.contentWindow.postMessage('ask','*');b.contentWindow.postMessage('1',location.origin);b.contentWindow.postMessage('2','/');b.contentWindow.postMessage('3','*')");
    comes(&mut h, "log.sort().join()", "null got 3,own answer");
}

const KEEP: &str = "<!DOCTYPE html><script>
const req=(r)=>new Promise((ok,no)=>{r.onsuccess=()=>ok(r.result);r.onerror=()=>no(r.error)});
const db=()=>new Promise((ok)=>{const r=indexedDB.open('d');r.onupgradeneeded=()=>r.result.createObjectStore('s');r.onsuccess=()=>ok(r.result)});
async function put(v){localStorage.k=v;document.cookie='k='+v+'; SameSite=None; Secure';document.cookie='lax='+v;const d=await db();await req(d.transaction('s','readwrite').objectStore('s').put(v,'k'));d.close();if(self.caches){const c=await caches.open('c');await c.put('/k',new Response(v))}}
async function get(){const d=await db();const v=await req(d.transaction('s').objectStore('s').get('k'));d.close();const c=self.caches&&await caches.match('/k');
return [localStorage.k,document.cookie.split('; ').filter(c=>/^(k|lax|served|strict)=/.test(c)).sort().join('&'),v,c?await c.text():undefined,await document.hasStorageAccess()].map(v=>v===undefined?'-':v).join()}
const job=async()=>{const a=location.search.slice(1).split(',');if(a[1])await put(a[1]);return a[0]+': '+await get()};
if(parent!==self){addEventListener('message',e=>parent.postMessage(e.data,'*'));job().then(t=>parent.postMessage(t,'*'),e=>parent.postMessage(e.name+e.message,'*'))}</script>";

#[test]
fn what_a_frame_keeps_is_kept_apart_by_the_page_it_is_in() {
    let _alone = crate::cookies::alone();
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let note = seen.clone();
    let url = serve(move |head, path| match path.split('?').next().unwrap() {
        "/keep" => {
            // Other tests have things of their own at this host.
            let cookie = head.lines().find_map(|l| l.strip_prefix("Cookie: ")).unwrap_or("").split("; ").filter(|c| ["k=", "lax=", "served=", "strict="].iter().any(|k| c.starts_with(k))).collect::<Vec<_>>().join("; ");
            let cookie = if cookie.is_empty() { "-".to_string() } else { cookie };
            note.lock().unwrap().push(format!("{} {cookie}", path.split_once('?').map_or("", |p| p.1)));
            html("Set-Cookie: served=1; SameSite=None; Secure\r\nSet-Cookie: strict=1; SameSite=Strict\r\n", KEEP)
        }
        "/around" => html("", &format!("<!DOCTYPE html><script>addEventListener('message',e=>parent.postMessage(e.data,'*'))</script><iframe src='{}'></iframe>", path.split_once('?').unwrap().1)),
        _ => page("", "function st(s){const f=document.createElement('iframe');f.src=s;document.body.append(f)}"),
    });
    let (here, there) = (url.as_str().trim_end_matches('/').to_string(), elsewhere(&url));
    let show = |h: &mut Hands, at: &str, wanted: &str| {
        h.eval(&format!("log=[];st('{at}')"));
        comes(h, "log.map(m=>m.split(' ').slice(1).join(' ')).join()", wanted);
    };
    // A site by itself, and then in a frame of another's page.
    let mut h = live(&url);
    h.eval("log=[]");
    let mut own = live(&Url::parse(&format!("{there}/keep?alone")).unwrap());
    own.eval("put('first').then(get).then(t=>document.title=t)");
    comes(&mut own, "document.title", "first,k=first&lax=first&served=1&strict=1,first,first,true");
    show(&mut h, &format!("{there}/keep?a"), "a: -,served=1,-,-,false");
    show(&mut h, &format!("{there}/keep?b,framed"), "b: framed,k=framed&served=1,framed,framed,false");
    show(&mut h, &format!("{there}/keep?c"), "c: framed,k=framed&served=1,framed,framed,false");
    // One of the page's own site in that is among strangers too, though the outermost page is its own.
    show(&mut h, &format!("{there}/around?{here}/keep?d,deep"), "d: deep,k=deep&served=1,deep,deep,false");
    // What it kept by itself is as it was, and so is the page's own.
    show(&mut h, "/keep?e", "e: -,served=1&strict=1,-,-,true");
    own.eval("get().then(t=>document.title='again '+t)");
    comes(&mut own, "document.title", "again first,k=first&lax=first&served=1&strict=1,first,first,true");
    let seen = seen.lock().unwrap();
    let asked = |what: &str| seen.iter().find(|s| s.starts_with(what)).unwrap_or_else(|| panic!("{what} of {seen:?}")).split_once(' ').unwrap().1.to_string();
    assert_eq!((asked("a").as_str(), asked("b,framed").as_str(), asked("c").as_str(), asked("d,deep").as_str(), asked("e").as_str()), ("-", "served=1", "served=1; k=framed", "-", "-"));
}

#[test]
fn a_frame_may_use_what_it_is_given() {
    let url = serve(|_, path| match path.split('?').next().unwrap() {
        "/try" => html("", "<!DOCTYPE html><script>addEventListener('click',()=>navigator.clipboard.writeText('x').then(()=>'wrote',e=>e.name).then(w=>navigator.mediaDevices.getUserMedia({audio:true}).then(()=>'heard',e=>e.name).then(m=>parent.postMessage(location.search+' '+w+' '+m,'*'))));parent.postMessage('there','*')</script><body style='height:90px'>"),
        "/shut" => html("Permissions-Policy: clipboard-write=(), microphone=()\r\n", "<!DOCTYPE html><script>var log=[];onmessage=e=>log.push(e.data)</script><body style='margin:0'><iframe style='border:0;display:block;width:200px;height:100px' allow='clipboard-write *;microphone *' src='/try?own'></iframe>"),
        _ => page("", "function add(attrs,src){document.body.insertAdjacentHTML('beforeend','<iframe '+attrs+' src=\"'+src+'\"></iframe>')}"),
    });
    crate::audio::device::PRETEND.set(true);
    let far = elsewhere(&url);
    let mut h = live(&url);
    for (attrs, at, wanted) in [
        ("", "/try?1".to_string(), "?1 wrote heard"),
        ("allow=\"clipboard-write 'none'; microphone 'none'\"", "/try?2".into(), "?2 NotAllowedError NotAllowedError"),
        ("", format!("{far}/try?3"), "?3 NotAllowedError NotAllowedError"),
        ("allow='clipboard-write; microphone'", format!("{far}/try?4"), "?4 wrote heard"),
        ("allow='clipboard-write; microphone https://else.example'", format!("{far}/try?5"), "?5 wrote NotAllowedError"),
        // Held apart from its origin it may be given the clipboard, but not the microphone: there is nobody to ask for.
        ("sandbox=allow-scripts allow='clipboard-write; microphone'", "/try?6".into(), "?6 wrote NotAllowedError"),
        ("sandbox=allow-scripts", "/try?7".into(), "?7 NotAllowedError NotAllowedError"),
    ].into_iter() {
        h.eval(&format!("log=[];for(const f of document.querySelectorAll('iframe'))f.remove();add({attrs:?},{at:?})"));
        comes(&mut h, "log.length", "1");
        pass(&mut h);
        h.press(50.0, 50.0, 1);
        comes(&mut h, "log.length>1?log[1].split(' ').slice(1).join(' '):''", wanted);
    }
    let mut h = live(&url.join("/shut").unwrap());
    comes(&mut h, "log.join()", "there");
    h.press(50.0, 50.0, 1);
    comes(&mut h, "log[1]||''", "?own NotAllowedError NotAllowedError");
}

/// What may only follow on something the user does: a tab, a file to keep, a question. Done so, and denied all the same.
#[test]
fn what_follows_a_click_is_denied_too() {
    const LINKS: &str = "<!DOCTYPE html><style>*{margin:0}a,button{display:block;width:200px;height:20px;border:0}</style><a target=_blank href='/tab'>tab</a><a download=f.txt href='data:text/plain,x'>keep</a><button onclick=\"parent.postMessage(confirm('sure?'),'*')\">ask</button>";
    let url = serve(|_, path| match path {
        "/links" => html("", LINKS),
        "/csp" => html("Content-Security-Policy: sandbox allow-scripts\r\n", LINKS),
        _ => page(
            "<iframe sandbox='allow-scripts allow-same-origin' src=/links></iframe><iframe sandbox='allow-scripts' src=/links></iframe><iframe src=/csp></iframe>\
             <iframe sandbox='allow-scripts allow-same-origin allow-popups allow-downloads allow-modals' src=/links></iframe><iframe sandbox='allow-scripts allow-popups' src=/links></iframe>",
            "document.querySelectorAll('iframe').forEach(f=>f.onload=()=>log.push('there'))",
        ),
    });
    let mut h = live(&url);
    comes(&mut h, "log.join()", "there,there,there,there,there");
    crate::dialogs::new_page(true);
    crate::dialogs::reach(crate::dialogs::tests::answered(true, "", false));
    crate::apart::acted();
    h.eval("log=[]");
    let tabs = |h: &mut Hands| {
        let mut out: Vec<Url> = crate::places::pages::opened();
        for _ in 0..30 {
            pass(h);
            out.extend(crate::apart::passed().into_iter().filter_map(|p| match p {
                crate::apart::Pass::Open(u) => Some(u),
                crate::apart::Pass::Notice(n) => panic!("{n}"),
                _ => None,
            }));
        }
        out.extend(crate::places::pages::opened());
        out.iter().map(|u| u.path().to_string()).collect::<Vec<_>>().join(" ")
    };
    for (n, tab) in [(0, ""), (1, ""), (2, ""), (3, "/tab"), (4, "/tab")] {
        let top = n as f32 * 100.0;
        h.press(100.0, top + 10.0, 1);
        assert_eq!(tabs(&mut h), tab, "{n}");
        if n < 4 {
            h.press(100.0, top + 30.0, 1);
            assert_eq!(tabs(&mut h), "", "{n}");
            assert_eq!(std::mem::take(&mut h.page.pending_keep).len(), (n == 3) as usize, "{n}");
        }
        h.press(100.0, top + 50.0, 1);
        comes(&mut h, "log.length", "1");
        assert_eq!(h.eval("log.pop().split(' ')[1]"), if n == 3 { "true" } else { "false" }, "{n}");
    }
    // What is opened from a sandbox is in it too, if that does not say that it escapes.
    let to = url.join("/tab").unwrap();
    crate::sandbox::first(&to);
    let _tab = live(&to);
    assert!(crate::sandbox::of(0).has(crate::sandbox::Flags::ESCAPE));
}

#[test]
fn a_sandbox_without_scripts_plays_nothing_by_itself() {
    crate::audio::device::PRETEND.set(true);
    let sound: String = crate::audio::decode::wav(&[0.0; 800], 1, 8000).iter().map(|b| format!("%{b:02x}")).collect();
    let url = serve(move |_, path| match path {
        "/play" => html("", &format!("<!DOCTYPE html><audio autoplay loop muted src='data:audio/wav,{sound}'></audio>")),
        _ => page("<iframe id=a sandbox=allow-same-origin src=/play></iframe><iframe id=b src=/play></iframe>", "const s=f=>{const m=f.contentDocument&&f.contentDocument.querySelector('audio');return m?m.readyState+' '+m.paused:''}"),
    });
    let mut h = live(&url);
    comes(&mut h, "s(a)+','+s(b)", "4 true,4 false");
}

#[test]
fn a_frame_makes_a_noise_by_leave_of_the_page_only() {
    crate::audio::device::PRETEND.set(true);
    let sound: String = crate::audio::decode::wav(&[0.0; 800], 1, 8000).iter().map(|b| format!("%{b:02x}")).collect();
    let url = serve(move |_, path| match path.split('?').next().unwrap() {
        "/play" => html("", &format!("<!DOCTYPE html><script>new Audio('data:audio/wav,{sound}').play().then(()=>'plays',e=>e.name).then(r=>parent.postMessage(location.search+' '+r,'*'))</script>")),
        "/shut" => html("Permissions-Policy: autoplay=()\r\n", "<!DOCTYPE html><script>addEventListener('message',e=>parent.postMessage(e.data,'*'))</script><iframe allow='autoplay *' src='/play?shut'></iframe>"),
        _ => page("", "function add(allow,src){const f=document.createElement('iframe');f.allow=allow;f.src=src;document.body.append(f)}"),
    });
    let far = elsewhere(&url);
    let mut h = live(&url);
    // Nobody has done anything here yet.
    h.eval(&format!("add('autoplay','{far}/play?early')"));
    comes(&mut h, "log.join()", "far ?early NotAllowedError");
    crate::audio::acted();
    h.eval(&format!("log=[];add('','/play?own');add(\"autoplay 'none'\",'/play?none');add('','{far}/play?far');add('autoplay','{far}/play?given');add('autoplay','{far}/shut')"));
    comes(&mut h, "log.sort().join()", "far ?far NotAllowedError,far ?given plays,far ?shut NotAllowedError,own ?none NotAllowedError,own ?own plays");
}
