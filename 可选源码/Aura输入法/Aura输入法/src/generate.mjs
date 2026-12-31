// Node 20+，参数为 lv_ime_pinyin.c、pinyin.txt、dict.txt，输出到标准输出。
import {readFileSync} from 'node:fs';
const [lv, han, words] = process.argv.slice(2).map(p => readFileSync(p, 'utf8'));
const readings = new Map(), table = new Map();
function add(key, value) {
    if (!table.has(key)) table.set(key, new Set());
    table.get(key).add(value);
}
for (const [,c,py] of han.matchAll(/^U\+([0-9A-F]+): (\S+)/gm)) {
    const ch = String.fromCodePoint(parseInt(c,16));
    if (/^[一-龥]$/.test(ch))
        readings.set(ch, py.normalize('NFD').replaceAll('u\u0308','v').replace(/\p{M}/gu,'').split(','));
}
const ranked = words.split('\n').map(s=>s.split(' ')).filter(([s])=>/^[一-龥]{1,4}$/.test(s))
    .sort((a,b)=>Number(b[1])-Number(a[1]));
for (const entry of 'ni你 hao好 wo我 shi是 de的 le了 men们 ta他 zai在 ma吗 zhong中 guo国 wen文 shu书 ru入 fa法 ai爱 jian见 jia家 da大 xie谢 ming明 tian天 yi一 xing行 chang长 hang行 chong重 lv绿 nv女'.split(' '))
    add(entry.slice(0,-1),entry.slice(-1));
for (const [s,n] of ranked) if(s.length===1 && n>=500)
    add(readings.get(s)?.[0] ?? '',s);
for (const [,py,chars] of lv.matchAll(/\{ "([a-z]+)", "([一-龥]+)" \}/g))
    for (const ch of chars) if(readings.get(ch)?.includes(py)) add(py,ch);
const gb = new TextDecoder('gb18030');
for(let a=176;a<=247;a++) for(let b=161;b<=254;b++){
    const ch = gb.decode(Uint8Array.of(a,b));
    for (const py of readings.get(ch)??[]) add(py,ch);
}
for(const pair of 'nihao你好 nihaoma你好吗 nihaoshijie你好世界 shijie世界 zhongguo中国 zhongwen中文 zhongwenshurufa中文输入法 shurufa输入法 shuru输入 pinyin拼音 pinyinshurufa拼音输入法 caozuoxitong操作系统 jishiben记事本 diannao电脑 xiexie谢谢 zaijian再见 women我们 woaini我爱你 huanying欢迎 ceshi测试 chongqing重庆 yinhang银行 yinyue音乐 kuaile快乐 zhangda长大 changcheng长城'.split(' ')){
    const [,py,s]=pair.match(/^([a-z]+)(.+)$/);
    add(py,s);
}
let count=0;
for(const [s] of ranked) {
    if(s.length<2) continue;
    const parts=[...s].map(c=>readings.get(c)?.[0]);
    if(parts.includes(undefined)) continue;
    const key=parts.join('');
    if(key.length>24) continue;
    add(key,s);
    if(++count===20000) break;
}
table.delete('');
const lines = [...table.keys()].sort().map(key => key+' '+[...table.get(key)].join(' '));
console.log('const 字典: &str = r#"'+lines.join('\n')+'\n"#;');
