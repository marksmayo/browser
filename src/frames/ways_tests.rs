//! The windows of frames as scripts see them, the places a page and its frames go back and on among, and what is
//! seen through a frame.

use super::boxed_tests::{comes, page, pixel};
use super::tests::{live, pass};
use crate::apart::tests::{html, serve};
use crate::interact::tests::Hands;

/// A page that does as the page around it says, and answers with what came of it.
const DOES: &str = "<!DOCTYPE html><script>const names=[];addEventListener('message',e=>{if(e.data.run){let r;try{r=eval(e.data.run)}catch(x){r=x.name}e.source.postMessage(location.search+' '+r,'*')}else{names.push(e.data);top.postMessage('seen '+e.data,'*')}})</script>";

fn told(h: &mut Hands, to: &str, run: &str, wanted: &str) {
    h.eval(&format!("log=[];{to}.postMessage({{run:{run:?}}},'*')"));
    comes(h, "log.map(m=>m.replace(/^\\w+ (\\?\\w+ | )?/,'')).join()", wanted);
}

#[test]
fn a_window_counts_its_frames_and_knows_their_names() {
    let url = serve(|_, path| match path {
        "/in" => html("", "<!DOCTYPE html><iframe name=deep></iframe><iframe></iframe>"),
        _ => page("<iframe name=one src=/in></iframe><object name=two data=/in></object><iframe name=three></iframe>", "const early=[length,typeof window[1]].join()"),
    });
    let mut h = live(&url);
    comes(&mut h, "length+' '+frames.one.length", "3 2");
    assert_eq!(
        h.eval("[window[0]===one,window[2]===frames.three,0 in window,3 in window,window[3],'one' in window,one.name,one[0]===one.deep,one.deep.parent===one,one.frames[1].length,frames===window].join()"),
        "true,true,true,false,,true,one,true,true,0,true"
    );
    // They are counted as they come and go, and a page may have a `length` of its own.
    assert_eq!(h.eval("document.querySelector('iframe').remove();document.body.append(document.createElement('iframe'),document.createElement('iframe'));[length,window[0]===frames[0],'one' in window].join()"), "4,true,false");
    assert_eq!(h.eval("window.length=7;length"), "7");
}

#[test]
fn windows_of_other_origins_show_no_more_than_they_may() {
    let url = serve(|_, path| match path {
        "/mid" => html("", &format!("{DOES}<iframe name=low></iframe><iframe name=''></iframe><script>document.querySelector('iframe').src='//127.0.0.1:'+location.port+'/low?low'</script>")),
        p if p.starts_with("/low") || p.starts_with("/side") => html("", DOES),
        _ => page("<iframe id=m name=mid></iframe><iframe id=s name=side></iframe>", "const far='//localhost:'+location.port;m.src=far+'/mid';s.src=far+'/side?side'"),
    });
    let mut h = live(&url);
    comes(&mut h, "frames.mid.length", "2");
    h.eval("var w=frames.mid,t=f=>{try{return String(f())}catch(e){return e.name}}");
    for (code, wanted) in [
        ("Object.getOwnPropertyNames(w).join()", "0,1,window,self,location,closed,frames,length,top,opener,parent,blur,close,focus,postMessage,then"),
        ("[Object.getPrototypeOf(w),String(Object.prototype.toString.call(w)),w.then,w.window===w,w.top===window,w.parent===window,w.closed].join()", ",[object Object],,true,true,true,false"),
        ("[t(()=>w.document),t(()=>w.name),t(()=>w[2]),t(()=>'x' in w),t(()=>'low' in w),t(()=>w.nothing),t(()=>w.location.href),t(()=>w.length=3),t(()=>delete w.low),t(()=>Object.defineProperty(w,'a',{value:1}))].join()", "SecurityError,SecurityError,SecurityError,SecurityError,true,SecurityError,SecurityError,SecurityError,SecurityError,SecurityError"),
        ("[w[0]===w.low,w.low.parent===w,w.low.top===window,w.low.length,w.low.closed,t(()=>w.low.document)].join()", "true,true,true,0,false,SecurityError"),
    ] {
        assert_eq!(h.eval(code), wanted, "{code}");
    }
    // One further in is sent a message, and answers; so are those beside one, and they do.
    told(&mut h, "frames.mid.low", "[name,parent===top,top.length,top[1]===top.side,parent[0]===window,parent.length,history.length>0].join()", "low,false,2,true,true,2,true");
    h.eval("log=[];heard=[];frames.mid.low.postMessage({run:\"top.side.postMessage({run:'e.source===top.mid.low&&e.source.parent===top.mid'},'*')\"},'*')");
    comes(&mut h, "log.join()", "own ?low undefined,own seen ?side true");
    assert_eq!(h.eval("heard[0].source===frames.mid.low"), "true");
    told(&mut h, "frames.side", "top.mid.low.postMessage('psst','*');top.mid.low.postMessage('no','http://else.example');1", "1,seen psst");
    // The name of a frame is what its window begins with; the count is kept as frames come and go.
    told(&mut h, "frames.mid", "document.querySelector('iframe').remove();length", "1");
    comes(&mut h, "frames.mid.length", "1");
}

#[test]
fn a_window_of_another_origin_goes_only_where_it_may_be_sent() {
    let url = serve(|_, path| match path.split('?').next().unwrap() {
        "/mid" => html("", &format!("{DOES}<iframe name=low src='/low?low'></iframe>")),
        "/gone" => html("", "<!DOCTYPE html><script>top.postMessage('gone '+location.search,'*')</script>"),
        "/low" | "/side" => html("", DOES),
        _ => page("<iframe id=m name=mid></iframe><iframe id=s name=side></iframe><iframe id=b name=box sandbox=allow-scripts src='/side?box'></iframe>", "const far='//localhost:'+location.port;m.src=far+'/mid';s.src=far+'/side?side'"),
    });
    let mut h = live(&url);
    comes(&mut h, "frames.mid.length", "1");
    // What is beside a frame, or around it, or beside that, is not for it to send elsewhere. The page here is of another origin than they.
    for (to, run) in [
        ("frames.side", "top.mid.location=location.origin+'/gone?1';0"),
        ("frames.side", "top.mid.low.location=location.origin+'/gone?2';0"),
        ("frames.side", "top.location=location.origin+'/gone?3';0"),
        ("frames.mid.low", "top.side.location=location.origin+'/gone?4';0"),
        ("frames.box", "top.side.location='http://localhost/gone?5';0"),
        ("frames.box", "top.mid.low.location='http://localhost/gone?6';0"),
    ] {
        told(&mut h, to, run, "0");
        for _ in 0..8 {
            pass(&mut h);
        }
        assert_eq!(h.eval("log.length+' '+(location.pathname==='/')"), "1 true", "{run}");
    }
    // Code is never for another origin.
    h.eval("log=[];frames.mid.low.location=\"javascript:top.postMessage('code','*')\"");
    // A page sends what is in its frames, however far in, and a page in a frame what is around it, if that is its own.
    h.eval("frames.mid.low.location=far+'/gone?7'");
    comes(&mut h, "log.join()", "far gone ?7");
    h.eval("log=[];m.src=far+'/mid?again'");
    comes(&mut h, "frames.mid.length", "1");
    told(&mut h, "frames.mid.low", "parent.location=location.origin+'/gone?8';0", "0,gone ?8");
}

/// What a page says of its places: how many, and where its frame is.
fn at(h: &mut Hands, wanted: &str) {
    comes(h, "history.length+' '+log.join()", wanted);
    for _ in 0..4 {
        pass(h);
    }
    assert_eq!(h.eval("history.length+' '+log.join()"), wanted);
    h.eval("log=[]");
}

const SAYS: &str = "<!DOCTYPE html><script>const say=w=>parent.postMessage(w+location.search+location.hash+' '+JSON.stringify(history.state),'*');say('load');onpopstate=e=>say('pop');addEventListener('message',e=>{eval(e.data)})</script>";

/// The same steps in a frame of the page's own origin and of another: as Chrome takes them.
fn goes_back_and_on(far: bool) {
    let url = serve(move |_, path| match path.split('?').next().unwrap() {
        "/f" => html("", SAYS),
        _ => page("<iframe id=f></iframe>", if far { "const o='//localhost:'+location.port;f.src=o+'/f?1'" } else { "const o='';f.src='/f?1'" }),
    });
    let mut h = live(&url);
    h.eval("addEventListener('message',()=>{log=log.map(m=>m.replace(/^(far|own) /,''))});addEventListener('popstate',e=>log.push('page '+JSON.stringify(e.state)));log=log.map(m=>m.replace(/^(far|own) /,''));var tell=w=>f.contentWindow.postMessage(w,'*')");
    at(&mut h, "1 load?1 null");
    // Each of these is a place more, whoever makes it.
    h.eval("tell(\"location='/f?2'\")");
    at(&mut h, "2 load?2 null");
    h.eval("tell(\"history.pushState({n:1},'','/f?3');say('at')\")");
    at(&mut h, "3 at?3 {\"n\":1}");
    h.eval("history.pushState('mine','')");
    at(&mut h, "4 ");
    h.eval("f.src=o+'/f?4'");
    at(&mut h, "5 load?4 null");
    // One in place of another is none.
    h.eval("tell(\"location.replace('/f?5')\")");
    at(&mut h, "5 load?5 null");
    h.eval("tell(\"history.replaceState(7,'');say(history.length+' at')\")");
    at(&mut h, "5 5 at?5 7");
    // Back through all of them, one by one. What another document made is loaded again, and finds its state.
    h.eval("history.back()");
    at(&mut h, "5 load?3 {\"n\":1}");
    assert_eq!(h.eval("JSON.stringify(history.state)"), "\"mine\"");
    h.eval("history.back()");
    at(&mut h, "5 page null");
    h.eval("tell('history.back()')");
    at(&mut h, "5 pop?2 null");
    // Several at once are one way for the frame, and one for the page.
    h.eval("tell('history.go(3)')");
    at(&mut h, "5 page \"mine\",load?5 7");
    // A frame that is gone leaves its places.
    h.eval("f.remove();history.back()");
    at(&mut h, "5 ");
    h.eval("history.back()");
    at(&mut h, "5 page null");
}

#[test]
fn the_page_and_a_frame_of_its_own_go_back_and_on_together() {
    goes_back_and_on(false);
}

#[test]
fn the_page_and_a_frame_of_another_origin_go_back_and_on_together() {
    goes_back_and_on(true);
}

#[test]
fn a_sandbox_goes_back_only_by_itself() {
    let url = serve(|_, path| match path.split('?').next().unwrap() {
        "/f" => html("", SAYS),
        _ => page("<iframe id=f sandbox='allow-scripts' src='/f?a'></iframe><iframe id=g sandbox='allow-scripts allow-same-origin' src='/f?b'></iframe>", "addEventListener('popstate',e=>log.push('page'))"),
    });
    let mut h = live(&url);
    comes(&mut h, "log.length", "2");
    h.eval("log=[];history.pushState(1,'')");
    for w in ["f", "g"] {
        h.eval(&format!("{w}.contentWindow.postMessage('history.back()','*')"));
        for _ in 0..10 {
            pass(&mut h);
        }
        assert_eq!(h.eval("log.join()+history.length+history.state"), "21", "{w}");
    }
    // Its own places it may go to, and no further.
    h.eval("f.contentWindow.postMessage(\"history.pushState(5,'');history.back()\",'*')");
    comes(&mut h, "log.join()+history.length", "null pop?a null3");
    h.eval("log=[];f.contentWindow.postMessage('history.go(-1)','*')");
    for _ in 0..10 {
        pass(&mut h);
    }
    assert_eq!(h.eval("log.join()+history.state"), "1");
}

#[test]
fn what_is_behind_a_frame_shows_through_it() {
    let url = serve(|_, path| match path {
        "/none" => html("", "<!DOCTYPE html><body style='margin:0'><div style='height:50px;background:#0000ff'></div>"),
        "/half" => html("", "<!DOCTYPE html><body style='margin:0;background:rgba(0,0,255,.5)'>"),
        "/full" => html("", "<!DOCTYPE html><body style='margin:0;background:#00ff00'>"),
        "/dark" => html("", "<!DOCTYPE html><html style='color-scheme:dark'><body style='margin:0'>"),
        _ => page("<iframe></iframe><iframe></iframe><iframe></iframe><iframe></iframe>", "document.body.style.background='#ff0000';document.querySelectorAll('iframe').forEach((f,i)=>f.src='//localhost:'+location.port+['/none','/half','/full','/dark'][i])"),
    });
    let mut h = live(&url);
    for (y, wanted) in [(20.0, 0x0000FF), (80.0, 0xFF0000), (250.0, 0x00FF00), (350.0, 0x121212)] {
        assert!((0..200).any(|_| pixel(&mut h, 100.0, y) == wanted), "at {y}: {:06x}", pixel(&mut h, 100.0, y));
    }
    let half = pixel(&mut h, 100.0, 150.0);
    assert!((half >> 16).abs_diff(0x80) < 3 && (half & 0xFF).abs_diff(0x80) < 3 && half & 0xFF00 == 0, "{half:06x}");
}

#[test]
fn an_object_holds_a_document_as_a_frame_does() {
    let url = serve(|_, path| match path {
        "/o" => html("", "<!DOCTYPE html><script>parent.postMessage('in '+(frameElement?frameElement.localName:'none')+' '+origin.slice(0,4),'*')</script>"),
        _ => page("<object id=a data=/o type='text/html'>no</object><object id=b type='text/html'>no</object><object id=c data='data:text/html,<script>parent.postMessage(`data `+origin,`*`)</script>'>no</object>", "b.data='//localhost:'+location.port+'/o'"),
    });
    let mut h = live(&url);
    comes(&mut h, "log.sort().join()", "far in none http,null data null,own in object http");
    assert_eq!(h.eval("[a.contentDocument!==null,b.contentDocument,c.contentDocument,a.contentWindow===window[0],length].join()"), "true,,,true,3");
}
