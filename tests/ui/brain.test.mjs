// The brain's wall: many projects and notes at ten window sizes, in both views (Mind and Map), checked by arithmetic only.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import * as L from "../../ui/lib/brain/layout.js";

const NOW=1798225200;
function data(){
 const org=JSON.parse(readFileSync(new URL("./wall-data.json", import.meta.url))), raw=org.projects; // invented
 const extra=["Night shift scheduler","Internationalisation toolkit","Rio","Invoice reader for contractors","Cold storage","Bakery demo","Voice notes","Map of deals","Studio booking / calendar sync"].map((name,i)=>({name,slug:"x"+i,category:["products/apps","lab","clients","studio","personal","clients","internal","studio",null][i],chats:i*3,active_at:NOW-86400*[1,5,40,90,200,12,.5,33,70][i]}));
 const P=[...raw.map((p,i)=>({...p,active_at:NOW-86400*[.2,3,1,2,20,40,90,120,1.5,5,9,1][i%12]*(1+i/20)})),...extra];
 const projects=P.map(p=>({id:p.slug,label:p.name,area:(p.category||"").split("/")[0]||"none",weight:Math.log2(2+(p.chats||0))+(p.status==="now"?3:p.status==="next"?1:0)+(NOW-p.active_at<172800?2:0),at:p.active_at,done:p.status==="done",chats:p.chats,status:p.status}));
 const T=["Keep every recipe in one folder","No phone calls before noon","Twelve paying bakeries by June","Which price do we show first?","Robin picks the colours before anyone starts to draw","Send offers with a working demo attached","Old drawings are not references","Session logs from the old computer count too","What does the bike shop pay for hosting?","Ship on Fridays","Retry failed fetches twice, then tell the owner in plain words"];
 const K=["decision","decision","goal","question","decision","lesson","lesson","fact","question","idea","lesson"];
 const memories=Array.from({length:150},(_,i)=>({id:"m"+i,label:T[i%11]+(i>10?" "+i:""),kind:K[i%11],project:i%5?projects[(i*7)%projects.length].id:null,area:i%5?projects[(i*7)%projects.length].area:null,at:NOW-86400*(150-i),created:NOW-86400*(150-i),pinned:i%40===0,near:i%40===0||i>146||(K[i%11]==="decision"&&i%2===0&&i>60)}));
 return {areas:org.categories.map(c=>({id:c.id,name:c.name})),projects,memories};
}
const D=data();D.quiet=new Set(D.projects.filter((p,i)=>i%3).map(p=>p.id));let bad=0;
const sizes=[[1440,780,0],[1920,1020,0],[1280,660,0],[1024,700,0],[900,900,0],[2560,1340,0],[390,520,1],[360,460,1],[430,560,1],[768,560,1]];
const {quiet,...ALL}=D;const sets={calm:{...D,memories:D.memories.map(m=>({...m,near:false}))},full:ALL,few:{...ALL,projects:D.projects.slice(0,5),memories:D.memories.slice(0,3)},none:{...ALL,memories:[]},noproj:{...ALL,projects:[]},big:{...ALL,projects:[...D.projects,...D.projects.map(p=>({...p,id:p.id+"_2",label:p.label+" two"}))]}};
for(const mind of [true,false])for(const [name,d] of Object.entries(sets))for(const [w,h,compact] of sizes){
 const top=compact?0:52,floor=compact?0:150,args={...d,w,h,now:NOW,mind,compact:!!compact,top,floor};
 const t=performance.now(),wall=L.layout(args),ms=performance.now()-t;
 const same=JSON.stringify(wall)===JSON.stringify(L.layout({...args,projects:[...d.projects].reverse(),memories:[...d.memories].reverse()}));
 const z=1/wall.zoom,W=wall.w,H=wall.h,T=top*z,F=floor*z; const near=wall.clips.filter(c=>c.near);let ovNear=0,ovAll=0,out=0,cut=0,head=0,nan=0,low=0;
 for(let i=0;i<wall.clips.length;i++)for(let j=i+1;j<wall.clips.length;j++)if(L.overlap(wall.clips[i],wall.clips[j])){ovAll++;if(wall.clips[i].near&&wall.clips[j].near)ovNear++}
 const f=wall.fig;
 for(const c of near){const b=L.bounds(c);if(b.x<0||b.r>W||b.y<T||b.b>H-F)out++;if(c.type==="project"&&c.title.cutShort)cut++;
  const n=Math.max(b.x,Math.min(b.r,f.head.x))-f.head.x,u=n/(f.head.r*(mind?L.WIDE:1)),v=Math.min(0,b.b-f.head.y)/f.head.r;if(u*u+v*v<.98)head++}
 for(const c of wall.clips){const a=L.knot(c),e=L.landing(a,f.head),p=L.hang(a,e,L.THREAD[c.fresh].slack,H-F-15);if(p.flat().some(v=>!Number.isFinite(v)))nan++;
  if(Math.hypot(p[0][0]-a.x,p[0][1]-a.y)>.6||Math.hypot(p.at(-1)[0]-e.x,p.at(-1)[1]-e.y)>.6)nan++;if(c.near&&Math.max(...p.map(q=>q[1]))>H-F)low++}
 const missing=d.projects.length-wall.clips.filter(c=>c.type==="project").length;
 const fail=ovNear||ovAll||out||cut>1||head||nan||low||!same||(!compact&&missing);if(fail)bad++;
 if(fail)console.log(fail?"FAIL":"ok  ",(mind?"mind ":"map  ")+name.padEnd(6),`${w}x${h}`,"near",near.length,"of",wall.clips.length,"s",wall.scale.toFixed(2),"z",wall.zoom.toFixed(2),Object.entries({ovNear,ovAll,out,cut,head,nan,low,diff:!same,missing}).filter(e=>+e[1]).join(" "),ms.toFixed(1)+"ms");
}
// adding a memory never moves a project
const a=L.layout({...ALL,w:1440,h:780,now:NOW,top:52,floor:150}),b=L.layout({...ALL,memories:[...D.memories,{id:"new",label:"A new one",kind:"idea",near:true,at:NOW,created:NOW}],w:1440,h:780,now:NOW,top:52,floor:150});
const pos=w=>JSON.stringify(w.clips.filter(c=>c.near&&c.type!=="memory").map(c=>[c.id,c.x,c.y]));test("a new note never moves a project",()=>assert.equal(pos(a),pos(b)));
const n=L.placeOne(a,{id:"z",label:"Placed later",kind:"idea",near:true,at:NOW,created:NOW},NOW);test("a note placed later covers nothing",()=>assert.ok(!a.clips.some(c=>c!==n&&c.near&&L.overlap(c,n))));
test("120 walls, half of each view: nothing overlaps, hangs outside, or misses its thread",()=>assert.equal(bad,0));

// ---------- what Arqab says and what the Mind hears ----------
import { greeting, plain } from "../../ui/lib/brain/greeting.js";
import { cited, doingNow, eventKey, agentName, fresh, mindData, places, weight } from "../../ui/lib/brain/sense.js";
test("the greeting says only what is known", () => {
  const at = new Date(2026, 11, 26, 9);
  assert.equal(plain(greeting({ at, needs: 2, plan: true, step: true })), "Good morning. Two things need you. Next in your plan:");
  assert.equal(plain(greeting({ at, move: true, plan: true })), "Good morning. All of your plan for now is done. Next for money:");
  assert.equal(plain(greeting({ at, move: true })), "Good morning. Your next step for money is:");
  assert.equal(plain(greeting({ at })), "Good morning.");
  assert.equal(plain(greeting({ at, needs: 0, plan: true })), "Good morning. All of your plan for now is done.");
  assert.equal(plain(greeting({ at, needs: 12 })), "Good morning. 12 things need you. ");
});
test("the Mind gets top areas, sized by chats and how warm they are", () => {
  const d = mindData({ tree: [{ id: "products", name: "Products" }], projects: [{ slug: "a", name: "A", category: "products/apps", chats: 10, last_chat_at: NOW }, { slug: "b", name: "B", category: "products", chats: 10, last_chat_at: NOW - 200 * 86400 }, { slug: "c", name: "C", category: null, chats: 9 }, { slug: "h", name: "H", category: "products", hidden: true }] }, NOW);
  assert.deepEqual(d.projects.map((p) => [p.slug, p.area]), [["a", "products"], ["b", "products"]]);
  assert.ok(d.projects[0].work > d.projects[1].work * 2); assert.equal(d.areas[0].note, "2 projects"); assert.equal(weight(0, NOW, NOW), 0);
});
test("a cited project is found in a link, and old events fire nothing", () => {
  assert.equal(cited("#/p/whisper-shelf"), "whisper-shelf"); assert.equal(cited("#/brain?project=a%20b"), "a b"); assert.equal(cited("#/money"), null);
  const e = [{ at: 1, agent: "x", kind: "tool", text: "t", project: "p" }, { at: 2, agent: "x", kind: "tool", text: "t", project: null }];
  assert.equal(fresh(e, null).length, 0); assert.equal(fresh(e, new Set()).length, 1); assert.equal(fresh(e, new Set(e.map(eventKey))).length, 0);
});
test("typed letters find sections and projects, best first", () => {
  const go = (q) => places(q, [{ name: "Money", href: "#/money" }], [{ name: "Money map", slug: "mm", chats: 3 }, { name: "Bike Repairs", slug: "f", chats: 21 }, { name: "Gone", slug: "g", hidden: true }]).map((p) => p.href);
  assert.deepEqual(go("mon"), ["#/money", "#/p/mm"]); assert.deepEqual(go("repairs"), ["#/p/f"]); assert.deepEqual(go("gone"), []); assert.deepEqual(go(" "), []);
});
test("a prompt is never shown as an agent's title", () => {
  assert.equal(agentName({ title: "Goal: say the price. Result: It costs 49 euros. Done when: the price and the support time …" }), "Say the price");
  assert.equal(agentName({ title: "You are an agent working for the owner of a small …", kind: "chat" }, "Arqab"), "Untitled chat in Arqab");
  assert.equal(agentName({ title: "Read facts.md, then say hello." }), "Read facts.md, then say hello."); assert.equal(agentName({ kind: "subagent" }), "Untitled agent");
});
test("the calm wall hangs only what is alive, and keeps the rest for zooming in", () => {
  const wall = L.layout({ ...D, memories: [], w: 1440, h: 780, now: NOW, mind: true, top: 52, floor: 76 }), near = wall.clips.filter((c) => c.near && c.type === "project");
  assert.ok(near.every((c) => !quiet.has(c.id))); assert.equal(wall.clips.filter((c) => c.type === "project").length, D.projects.length);
});
test("a phone shows five projects, agents at work and Now first, and one cell for the rest; the brain is whole", () => {
  const list = D.projects.map((p, i) => (i === 7 ? { ...p, keep: true, weight: 0 } : p));
  for (const [w, h] of [[390, 490], [360, 420], [430, 560]]) {
    const wall = L.layout({ ...ALL, projects: list, memories: [], w, h, now: NOW, mind: true, compact: true }), c = wall.clips, f = wall.fig.head;
    assert.ok(c.length >= 4 && c.length <= 6 && c.length === new Set(c.map((x) => x.id)).size, `${c.length} cells`); assert.ok(c.some((x) => x.id === list[7].id)); assert.equal(c.at(-1).ref.label, `and ${list.length - c.length + 1} more`); assert.ok(c.filter((x) => x.ref.status === "now").length >= 2);
    const at = c.slice(0, -1).map((x) => ALL.areas.findIndex((a) => a.id === x.ref.area)); assert.deepEqual(at, [...at].sort((a, b) => a - b), "area by area, always in the same order");
    assert.ok(f.y + f.r * 1.25 <= h && f.x - f.r * L.WIDE * 1.2 >= 0, `${w}x${h}`); assert.ok(c.every((x) => L.bounds(x).b < f.y - f.r * .9));
  }
});
test("an area's name is never cut in a word", () => {
  for (const w of [1240, 1280, 1440, 1920]) for (const l of L.layout({ ...ALL, areas: [{ id: ALL.areas[0].id, name: "R&D / experiments" }, ...ALL.areas.slice(1)], memories: [], w, h: 780, now: NOW, top: 56, floor: 76 }).labels) assert.ok(l.short === l.name || (l.name.startsWith(l.short) && /^\W/.test(l.name.slice(l.short.length))), l.short);
});
test("what an agent does is said in everyday words", () => { assert.equal(doingNow("Bash"), "Running a command"); assert.equal(doingNow("mcp__Claude_Browser__browser_batch"), "Using the browser"); assert.equal(doingNow(null), "Thinking"); assert.equal(doingNow("SendUserFile"), "Working"); });

test("with a few projects every area has its own columns, and its cells hang under its name", () => {
  const areas=["clients","products","studio","lab"].map(id=>({id,name:id})), count={clients:2,products:2,studio:2,lab:1};
  const projects=areas.flatMap(({id})=>Array.from({length:count[id]},(_,i)=>({id:`p:${id}${i}`,label:`${id} ${i}`,area:id,weight:3-i,at:NOW-86400*(i+1),done:false,chats:3,status:"now"})));
  for(const w of [1024,1440,1920]) for(const mind of [true,false]){
    const wall=L.layout({areas,projects,memories:[],w,h:900,now:NOW,mind,top:56,floor:76});
    assert.equal(new Set(wall.labels.map(l=>l.x)).size,4);
    for(const c of wall.clips){ const l=wall.labels.find(x=>x.id===c.area); assert.ok(c.x>=l.x-1&&c.x+c.w<=l.x+l.w+12,`${c.id} at ${w}`); }
    for(const l of wall.labels) assert.ok(wall.clips.some(c=>c.area===l.id&&Math.abs(c.x-l.x)<12),`${l.id} has a cell under its name at ${w}`);
  }
});

test("two notes that look alike say what sets them apart", async () => {
  const { notesSaid } = await import("../../ui/lib/brain/model.js"), at = Date.UTC(2026, 11, 7, 12) / 1000, N = (label, project, t) => ({ label, kind: "fact", at: t, m: { project } }), items = new Map([["p:a", { label: "Shop" }]]);
  const said = notesSaid([N("Same", "a", at), N("Same", null, at), N("Same", "a", at + 3600), N("Other", "a", at)], items);
  assert.equal(said[1], "Fact, 7 Dec"); assert.equal(said[3], "Fact, Shop, 7 Dec"); assert.match(said[0], /^Fact, Shop, 7 Dec, \d\d:\d\d$/); assert.equal(new Set(said.slice(0, 3)).size, 3);
});

const M = await import("../../ui/lib/brain/model.js");
test("the Mind's line says what is new, since when, and plainly when nothing is", () => {
  const at = (d, h) => +new Date(2026, 11, d, h) / 1000, now = at(27, 15);
  assert.equal(M.newsLine(3, at(26, 15), now).text, "3 new since yesterday"); assert.equal(M.newsLine(1, at(27, 9), now).text, "1 new since 09:00"); assert.equal(M.newsLine(2, at(24, 9), now).text, "2 new since Thursday");
  const l = M.newsLine(0, at(2, 9), now, { id: "m:x", label: "Send offers with a demo", at: at(1, 9) }); assert.equal(l.text, "Nothing new since 2 Dec."); assert.deepEqual([l.last.id, l.last.text], ["m:x", "Send offers with a demo"]); assert.equal(M.newsLine(0, at(2, 9), now, null).last, null);
  const all = [{ id: "a", created: now - 60 }, { id: "b", created: now - 9 * 86400 }, { id: "c" }];
  assert.deepEqual([...M.newsOf({ since: 5, ids: ["c"] }, all, now).ids], ["c"]); assert.deepEqual([...M.newsOf(undefined, all, now).ids], ["a"], "an older server: written since yesterday");
});
test("equal titles are told apart by project and day, by the time only when that is the same too", () => {
  const at = (d, h, m) => +new Date(2026, 11, d, h, m) / 1000, r = (id, title, project, t) => ({ id, title, project, at: t, href: id });
  const l = M.chatLines([r("1", "Label sheet", "Crumbledesk", at(26, 9, 5)), r("2", "Label sheet", "Tandemoose", at(26, 9, 5)), r("3", "Label sheet", "Crumbledesk", at(27, 9, 5))]);
  assert.deepEqual(l.map((x) => [x.id, x.meta]), [["3", "Crumbledesk, 27 Dec, 2 times"], ["2", "Tandemoose, 26 Dec"]]);
  assert.deepEqual(M.tellApart([{ label: "A", facts: ["Note"], at: at(2, 9, 5) }, { label: "a", facts: ["Note"], at: at(2, 9, 7) }, { label: "B", facts: ["Note", ""], at: 0 }]), ["Note, 2 Dec, 09:05", "Note, 2 Dec, 09:07", "Note"]);
});
test("the best name comes first in what is found", () => {
  assert.deepEqual(["Relabel", "Print a label", "Labels", "Label", "Nothing"].map((t) => M.closeness(t, "label")), [3, 2, 1, 0, 4]);
});
test("on a phone what is new hangs first, whole, and never makes the wall fuller", () => {
  const five = D.projects.slice(0, 5), news = ["Every bakery that printed a label in its first three days stayed", "Odalie opens a second shop", "Frost dates come from three weather stations", "Ask before Friday", "One more"].map((label, i) => ({ id: `new${i}`, label, kind: "lesson", project: five[i].id, area: five[i].area, at: NOW - i * 60, near: true }));
  for (const [w, h] of [[390, 560], [430, 620]]) {
    const wall = L.layout({ ...D, projects: five, memories: news, w, h, now: NOW, mind: true, compact: true, top: 0, floor: 0 }), notes = wall.clips.filter((c) => c.type === "memory");
    assert.deepEqual(notes.map((c) => c.id).sort(), ["new0", "new1", "new2", "new3"], `${w}`); assert.ok(wall.clips.length <= 6);
    for (const c of notes) { assert.ok(c.near); assert.equal(c.title.lines.join(" ").replace(/\s+/g, " "), news.find((n) => n.id === c.id).label); }
    for (const c of wall.clips) for (const o of wall.clips) if (c !== o) assert.ok(!L.overlap(c, o));
  }
});
const few = (n) => D.projects.slice(0, n), fresh1 = (i, p) => ({ id: `new${i}`, label: ["Print the first label together with the bakery", "Odalie opens a second shop at the harbour", "Frost dates come from three weather stations", "Ask before Friday"][i], kind: "lesson", project: p.id, area: p.area, at: NOW - i * 60, created: NOW - i * 60, near: true });
const inside = ([x, y], c, g = 0) => x > c.x - g && x < c.x + c.w + g && y > c.y - g && y < c.y + c.h + g;
test("on a phone every thread is one soft line that passes behind no other cell", () => {
  for (const [w, h] of [[390, 520], [390, 580], [430, 620], [360, 460]]) for (const mind of [true, false]) for (const news of mind ? [0, 1, 2, 3, 4] : [0]) for (const n of [2, 5, 7, 8, 14]) {
    const list = few(n), wall = L.layout({ ...D, projects: list, memories: Array.from({ length: news }, (_, i) => fresh1(i, list[i % n])), w, h, now: NOW, mind, compact: true }), way = L.fan(wall.clips), H = wall.fig.head;
    for (const c of wall.clips) {
      const p = way.get(c.id), pts = L.flow([...p.path, [H.x + (p.at - .5) * H.r, H.y]]), at = `${w}x${h} ${mind} ${news} ${n} ${c.id}`;
      for (const o of wall.clips) if (o !== c) assert.ok(!pts.some((q) => inside(q, o)), `${at} behind ${o.id}`);
      for (let i = 2; i < pts.length; i++) { const a = Math.atan2(pts[i - 1][1] - pts[i - 2][1], pts[i - 1][0] - pts[i - 2][0]), b = Math.atan2(pts[i][1] - pts[i - 1][1], pts[i][0] - pts[i - 1][0]); assert.ok(Math.abs(Math.atan2(Math.sin(b - a), Math.cos(b - a))) < .5, `${at} turns a corner`); }
    }
  }
});
test("on a desk new notes hang beside the brain, wide, with a free thread, and move no project", () => {
  for (const [w, h] of [[1440, 830], [1100, 730], [1280, 660], [1920, 1000]]) for (const n of [5, 7]) {
    const args = { ...D, projects: few(n), w, h, now: NOW, mind: true, top: 92, floor: 76 }, wall = L.layout({ ...args, memories: [0, 1, 2].map((i) => fresh1(i, few(n)[i])) }), notes = wall.clips.filter((c) => c.beside), B = wall.fig.head;
    assert.equal(notes.length, 3, `${w}`); assert.equal(new Set(notes.map((c) => c.beside)).size, 2, "both sides"); assert.equal(pos(wall), pos(L.layout({ ...args, memories: [] })));
    for (const c of notes) { assert.ok(c.title.lines.length <= 3, `${w}: ${c.title.lines.length} lines`); for (const o of wall.clips) if (o !== c && o.near) { assert.ok(!L.inward(c, B).some((q) => inside(q, o)), `${w}: behind ${o.id}`); if (o.type === "project") assert.ok(!L.hang(L.knot(o), B, L.THREAD[o.fresh].slack).some((q) => inside(q, c)), `${w}: ${o.id} behind the note`); } }
  }
});
