#!/usr/bin/env python3
"""FIP-0001 stage 1 defect list, ported to crates/skyzfs-proved at origin/main 8f83739c.
Usage: port_defects.py WORKTREE OUTDIR [ID ...]   (plants one at a time, restores after each)"""
import json, os, re, subprocess, sys, time

M="crates/skyzfs-proved/src/maps.rs"; I="crates/skyzfs-proved/src/intent.rs"
F="crates/skyzfs-proved/src/intent/format.rs"; L="crates/skyzfs-local/src/inplace/state/maps.rs"
D={}  # id -> list of ops
def d(id,*ops): assert id not in D,id; D[id]=list(ops)
def r(file,fn,old,new,all=False): return ("r",file,fn,old,new,all)
def clone(file,src,new,caller,edits,callname=None,count=1):
    """copy fn `src` (with its contract and proof) as `new` with the edits, and call it from `caller`"""
    return ("c",file,src,new,caller,edits,callname,count)

def span(text,fn):
    m=re.search(r'(?m)^[ \t]*(?:pub(?:\([a-z]+\))? )?fn '+fn+r'\b',text); assert m,fn
    s=m.start(); ind=len(m.group(0))-len(m.group(0).lstrip())
    e=re.compile(r'(?m)^'+' '*ind+r'\}\n').search(text,s); assert e,fn
    return s,e.end()
def sub1(body,old,new,all=False):
    assert old in body,("missing",old)
    return body.replace(old,new) if all else body.replace(old,new,1)
def apply(root,ops,saved):
    for op in ops:
        p=os.path.join(root,op[1]); t=open(p).read(); saved.setdefault(p,t)
        if op[0]=="r":
            _,_,fn,old,new,al=op
            if fn is None: t=sub1(t,old,new,al)
            else:
                s,e=span(t,fn); t=t[:s]+sub1(t[s:e],old,new,al)+t[e:]
        else:
            _,_,src,name,caller,edits,callname,count=op
            s,e=span(t,src); body=t[s:e]
            body=re.sub(r'\bfn '+src+r'\b','fn '+name,body,1)
            for o,n in edits: body=sub1(body,o,n)
            cs,ce=span(t,caller); c=t[cs:ce]
            call=callname or (("self." if "&self" in t[s:e] else "")+src+"(")
            c=sub1(c,call,call.replace(src+"(",name+"("))
            t=t[:cs]+c+t[ce:]
            s,e=span(t,src); t=t[:e]+"\n"+body+t[e:]
        open(p,"w").write(t)

# ---------------- maps
d("M01",r(M,"shape","let bits = blocks / 64 + if blocks.is_multiple_of(64) { 0 } else { 1 };","let bits = blocks / 64;"))
d("M02",r(M,"shape","let summary = bits / 64 + if bits.is_multiple_of(64) { 0 } else { 1 };","let summary = bits / 64;"))
d("M03",r(M,"summary_base","self.base + map * (self.summary + self.bits)","self.base + map * self.bits"))
d("M04",r(M,"words","MAPS * (summary + bits)","(MAPS - 1) * (summary + bits)"))
d("M05",r(M,"contains","& (1u64 << (block % 64)) != 0","!= 0"))
d("M06",r(M,"contains","& (1u64 << (block % 64)) != 0","& (1u64 << (block % 64)) != 0 && region.load(self.summary_base(map)) != 0"))
d("M07",r(M,"note_word","region.store(at, summary | one);","let _ = at;"))
d("M08",r(M,"note_word","region.store(at, summary | one);","region.store(at, one);"))
NOTE="self.note_word(region, map, word);"; ST="region.store(at, bits | mask);"
AFTER=[(NOTE,""),("            region.store(at, bits | mask);\n        }\n",f"            region.store(at, bits | mask);\n        }}\n        {NOTE}\n")]
def addc(id,caller,edits,call="self.add("): d(id,clone(M,"add","add_d",caller,edits,call))
addc("M09","insert",AFTER)
addc("M10","insert",[(ST,"region.store(at, bits | mask | (mask << 1)); region.store(at, bits | mask);")])
d("M11",r(M,"insert","self.add(region, map, (block / 64) as usize, bit);","let _ = bit;"))
addc("M12","insert",[(ST,"region.store(at, mask);")])
addc("M13","insert",[(ST,"region.store(at, 0); region.store(at, bits | mask);")])
d("M14",r(M,"insert","|| self.contains(region, map, block)","|| self.word(region, map, (block / 64) as usize) != 0"))
addc("M15","insert",[(ST,"let end = self.end(); let kept = region.load(end); region.store(end, 0); region.store(end, kept); region.store(at, bits | mask);")])
d("M16",r(M,"insert","self.add(region, map, (block / 64) as usize, bit);","self.add(region, map, (block / 64) as usize, bit); if map + 1 < MAPS { self.add(region, map + 1, (block / 64) as usize, bit); }"))
addc("M17","insert_range",[(NOTE,"")])
MASK="let mask = (u64::MAX >> (64 - take)) << within;"
d("M18",clone(M,"range_step","range_step_d","insert_range",[(MASK,"let mask = u64::MAX >> (64 - take);")],"range_step("))
d("M19",clone(M,"range_step","range_step_d","insert_range",[(MASK,"let mask = u64::MAX;")],"range_step("))
d("M20",r(M,"insert_range","while block < end\n","while end >= 64 && block <= end - 64\n"))
d("M21",r(M,"insert_range","self.end_of(first, count)","first.saturating_add(count)"))
d("M22",clone(M,"end_of","end_of_d","insert_range",[("first.saturating_add(count)","first.wrapping_add(count)")]))
addc("M23","insert_range",[(ST,"region.store(at, mask);")])
addc("M24","insert_range",[(ST,"region.store(at, u64::MAX); region.store(at, bits | mask);")])
addc("M25","insert_range",[("if bits | mask != bits {","if bits & mask == 0 {")])
addc("M26","insert_range",AFTER)
d("M27",r(L,"set_words",".flat_map(",".take(1).flat_map("))
d("M28",r(L,"set_words",".filter(|&word| self.union(region, maps, word) != 0)",".filter(|&word| maps.iter().all(|&map| self.word(region, map, word) != 0))"))
d("M29",r(L,"set_words",".filter(|&word| self.union(region, maps, word) != 0)",""))
d("M30",r(L,"set_words","words.sort_unstable();",""))
d("M31",r(M,"noted_words","rest = others;","rest = 0;"))
d("M32",r(M,"noted_words","while i < self.summary\n","while i < self.summary && i < 1\n"))
d("M33",r(M,"noted_words","words.push(i * 64 + lowest as usize);","words.push(i + lowest as usize);"))
CL="region.store(base + word, 0);"; ADD="self.add(region, to, word, bits);"
d("M34",r(M,"move_words",CL,""),r(M,"move_words",ADD,CL+" "+ADD))
d("M35",r(M,"move_words",CL,""))
d("M36",r(M,"move_words","self.clear_summary(region, from);",""))
def mv(id,edits): addc(id,"move_words",edits,"self.add(")
mv("M37",[(NOTE,"")]); mv("M38",AFTER)
mv("M39",[(ST,"region.store(at, mask);")])
mv("M40",[(ST,"region.store(at, bits ^ mask);")])
mv("M41",[("if bits | mask != bits {","if bits == 0 {")])
d("M42",r(M,"move_words",CL,"let both = self.word(region, to, word); region.store(base + word, both); "+CL))
d("M43",r(M,"move_words","let mut j: usize = 0;","self.clear_summary(region, from);\n        let mut j: usize = 0;"))
mv("M44",[(ST,"region.store(at, u64::MAX); region.store(at, bits | mask);")])
mv("M45",[(ST,"region.store(at, u64::MAX);")])
d("M46",r(M,"clear_words","let mut j: usize = 0;","self.clear_summary(region, map);\n        let mut j: usize = 0;"))
d("M47",clone(M,"clear_words","clear_words_d","clear",[("region.store(base + word, 0);","")]))
d("M48",clone(M,"clear_words","clear_words_d","clear",[("self.clear_summary(region, map);","")]))
d("M49",r(M,"clear_summary","while i < self.summary\n","while i < self.summary && i < 1\n"))
d("M50",clone(M,"clear_words","clear_words_d","clear",[("let mut j: usize = 0;","let mut j: usize = if words.len() > 0 { 1 } else { 0 };")]))
d("M51",r(M,"clear","self.clear_words(region, map, &words);","self.clear_words(region, map, &words);\n        let next = (map + 1) % MAPS;\n        let more = self.noted_words(region, next);\n        self.clear_words(region, next, &more);"))
PW="        region.store(at, value);\n"
d("M52",r(M,"put_word",NOTE,""),r(M,"put_word",PW,PW+"        if value != 0 { "+NOTE+" }\n"))
d("M53",r(M,"put_word",NOTE,""))
d("M54",r(M,"put_word",PW,"        let there = region.load(at); region.store(at, there | value);\n"))
d("M55",r(M,"put_word",PW,"        if value != 0 { region.store(at, value); }\n"))
RM="region.store(at, bits & !mask);"
d("M56",r(M,"remove_range",RM,"region.store(at, 0);"))
d("M57",r(M,"remove_range","while block < end\n","while end >= 64 && block <= end - 64\n"))
d("M58",r(M,"remove_range","if bits & mask != 0 {","if bits & mask == mask {"))
d("M59",r(M,"remove_range",RM,RM+" let s = self.summary_base(map) + (word / 64) as usize; let noted = region.load(s); region.store(s, noted & !(1u64 << (word % 64)));"))
d("M60",r(M,"remove_range","self.end_of(first, count)","first.saturating_add(count)"))
d("M61",r(M,"remove_range",RM,"region.store(at, 0); "+RM))
mv("M62",[(NOTE,"")]); mv("M63",[(ST,"region.store(at, mask);")])
d("M64",r(M,"move_words",CL,""))
d("M65",r(M,"move_words","self.clear_summary(region, from);",""))
d("M66",r(M,"move_words","let base = self.bits_base(from);","let own = self.noted_words(region, from);\n        let words: &[usize] = own.as_slice();\n        let base = self.bits_base(from);"))
d("M67",r(M,"move_words","while j < words.len()\n","while j < words.len() && j < 1\n"))
d("M68",r(M,"clear_words","region.store(base + word, 0);",""))
d("M69",r(M,"clear_words","let base = self.bits_base(map);","let own = self.noted_words(region, map);\n        let words: &[usize] = own.as_slice();\n        let base = self.bits_base(map);"))
d("M70",r(M,"clear_words","self.clear_summary(region, map);",""))
d("M71",r(L,"weight",".map(|i| u64::from(self.0.summary_word(&region, map, i).count_ones()))",".map(|i| u64::from(self.0.summary_word(&region, map, i) != 0))"))
d("M72",r(L,"weight",".sum()",".sum::<u64>() * 0"))
B="blocks_from"
d("M73",r(L,B,"for i in first_word / 64..self.0.summary_words() {","for i in 0..self.0.summary_words() {"))
d("M74",r(L,B,"bits &= u64::MAX << (from % 64);",""))
d("M75",r(L,B,"summary &= u64::MAX << (first_word % 64);",""))
d("M76",r(L,B,"blocks.len() >= limit.max(1)","blocks.len() > limit.max(1)"))
d("M77",r(L,B,"return (blocks, Some(block));","let last = blocks.last().copied(); return (blocks, last);"))
d("M78",r(L,B,"return (blocks, Some(block));","return (blocks, None);"))
d("M79",r(L,B,"limit.max(1)","limit"))
d("M80",r(L,B,"if block >= self.0.blocks() {","if false {"))
d("M81",r(L,B,"if word == first_word {","if word >= first_word {"))
d("M82",r(L,B,"let mut bits = self.union(region, maps, word);","let mut bits = self.union(region, &maps[..maps.len().min(1)], word);"))
d("M83",r(M,"first_in_words","return if block < end { Some(block) } else { None };","return Some(block);"))
d("M84",r(M,"first_in","while i <= last_word / 64\n","while i <= first_word / 64\n"))
d("M85",r(M,"first_in_word","let bits = from_on(self.union(region, maps, self.summary + word as usize), word, from);","let bits = self.union(region, maps, self.summary + word as usize);"))
d("M86",r(M,"first_in_word","let (at, _) = take_lowest(bits);","let at = 63 - bits.leading_zeros();"))
d("M87",r(M,"first_in","let end = if until < self.blocks { until } else { self.blocks };","let end = until;"))
d("M89",r(L,"blocks","if block < self.0.blocks() {","if true {"))
d("M90",r(L,"blocks","words.dedup();",""))
d("M91",r(L,"blocks",".flat_map(",".take(1).flat_map("))
d("M92",r(M,"word","{ region.load(self.bits_base(map) + word) } else { 0 }","{ if region.load(self.summary_base(map) + word / 64) & (1u64 << ((word % 64) as u64)) != 0 { region.load(self.bits_base(map) + word) } else { 0 } } else { 0 }"))
d("M93",r(M,"summary_base","self.base + map * (self.summary + self.bits)","self.base + map * (self.summary + self.bits) + self.bits"),
        r(M,"bits_base","self.summary_base(map) + self.summary","self.summary_base(map) - self.bits"))
d("M94",r(M,"move_into"," || from == to",""),r(M,"move_words"," || from == to",""))
d("M95",r(M,"move_words"," || from == to",""))
d("M96a",r(M,"move_words","if word >= self.bits {\n                continue;\n            }",""))
d("M96b",r(M,"clear_words","word < self.bits && ",""))
d("M96c",r(M,"put_word"," || word >= self.bits",""))
d("M97a",r(M,"insert"," || block >= self.blocks",""))
d("M97b",r(M,"contains"," && block < self.blocks",""))
d("M98a",r(M,"contains","map < MAPS && ",""))
d("M98b",r(M,"word","map < MAPS && ",""))
d("M98c",r(M,"summary_word","map < MAPS && ",""))
d("M98d",r(M,"insert","map >= MAPS || ",""))
for k,fn in zip("efghij",["insert_range","remove_range","noted_words","clear","clear_words","union"]):
    if fn=="union": d("M98"+k,r(M,fn,"if maps[j] < MAPS {","if true {"))
    else: d("M98"+k,r(M,fn,"if map >= MAPS {","if false {"))
d("M98k",r(M,"put_word","map >= MAPS || ",""))
d("M98l",r(M,"move_into","from >= MAPS || to >= MAPS || ",""))
d("M98m",r(M,"move_words","from >= MAPS || to >= MAPS || ",""))

# ---------------- intent
d("I01",r(I,"regions_of","(end - 1) / self.region_blocks + 1","(end - 1) / self.region_blocks"))
d("I02",r(I,"regions_of","(end - 1) / self.region_blocks + 1","{ let e = end / self.region_blocks + 1; let n = self.regions(); if e < n { e } else { n } }"))
d("I03",r(I,"regions_of","let end = if end < self.blocks { end } else { self.blocks };",""))
d("I04",r(I,"regions_of","first.saturating_add(count)","first.wrapping_add(count)"))
d("I05",r(I,"blocks_of","(first, if self.region_blocks < rest { self.region_blocks } else { rest })","(first, self.region_blocks)"))
d("I06",r(I,"regions","parts(self.blocks, self.region_blocks)","self.blocks / self.region_blocks"))
NEW="while region < regions\n"; DT="dirty: vec![true; pages + 1],"
d("I07",r(I,"new",NEW,"while region < 0\n"))
d("I08",r(I,"new",NEW,"while region + 1 < regions\n"))
d("I09",r(I,"new",DT,"dirty: { let mut v = vec![false; pages + 1]; v[0] = true; if pages >= 1 { v[1] = true; } v },"))
d("I10",r(I,"new","durable: vec![0; bits.len()],","durable: bits.clone(),"))
d("I11",r(I,"new",DT,"dirty: { let mut v = vec![true; pages + 1]; v[0] = false; v },"))
d("I96",r(I,"new",DT,"dirty: vec![false; pages + 1],"))
COND="is_set(&self.bits, region) && is_set(&self.durable, region)"
d("I12",r(I,"covers","let regions = self.shape.regions_of(first, count);","if true { return true; }\n        let regions = self.shape.regions_of(first, count);"))
d("I13",r(I,"covers",COND,"is_set(&self.bits, region)"))
d("I14",r(I,"covers",COND,"is_set(&self.durable, region)"))
d("I15",r(I,"covers","if !("+COND+") {","if "+COND+" {"),r(I,"covers","return false;","return true;"),r(I,"covers","        true\n    }","        false\n    }"))
d("I16",r(I,"covers","while region < regions.end\n","while region < regions.end && region == regions.start\n"))
d("I17",r(I,"covers",COND,COND+" && !self.dirty[(region / PER_PAGE + 1) as usize]"))
d("I95",r(I,"covers","if !("+COND+") {","if true {"))
d("I18",r(I,"unnamed_of","!is_set(&self.bits, region)","!is_set(&self.durable, region)"))
d("I19",r(I,"unnamed_of","!is_set(&self.bits, region)","is_set(&self.bits, region)"))
d("I20",r(I,"named","while region < regions\n","while region < regions && region < PER_PAGE\n"))
d("I21",r(I,"named_count"," && region % PER_PAGE + 64 <= PER_PAGE",""))
d("I22",r(I,"named_count"," && regions - region >= 64",""))
MK="mark(&mut self.dirty, (region / PER_PAGE + 1) as usize);"
d("I23",r(I,"set","if !is_set(&self.durable, region) {","if false {"))
d("I24",r(I,"set","while region < regions.end\n","while region < regions.end && region == regions.start\n"))
d("I25",clone(I,"put","put_d","set",[("bits[word] |= bit;","bits[word] = bit;")],"put("))
d("I26",r(I,"set","put(&mut self.bits, region);","if is_set(&self.bits, region) { region += 1; continue; }\n            put(&mut self.bits, region);"))
d("I27",r(I,"set","put(&mut self.bits, region);","put(&mut self.bits, region);\n            put(&mut self.durable, region);"))
d("I28",r(I,"set",MK,"mark(&mut self.dirty, 1);"))
d("I29",r(I,"set","if !is_set(&self.durable, region) {","if true {"))
d("I30",clone(I,"put","put_d","set",[("bits[word] |= bit;","bits[word] |= bit | (bit << 1);")],"put("))
W="write_begin"; ND="narrow(&mut self.durable, from, &words);"; NC="narrow(covered, 0, &words);"; US="self.unsynced[page - 1] = Some(words.clone());"
d("I31",r(I,W,NC,""))
d("I32",r(I,W,ND,""))
d("I33",r(I,W,ND,"widen(&mut self.durable, from, &words);"))
d("I34",r(I,W,US,""))
d("I35",r(I,W,"self.dirty[page] = false;",""))
d("I36",r(I,W,"if self.dirty[page] {","if self.dirty[page] && writes.len() > 0 { self.dirty[page] = false; } else if self.dirty[page] {"))
d("I37",r(I,W,US,"let mut m = words.clone(); if let Some(old) = &self.unsynced[page - 1] { widen(&mut m, 0, old); } self.unsynced[page - 1] = Some(m);"))
d("I38",r(I,W,US,"let mut m = words.clone(); if let Some(old) = &self.unsynced[page - 1] { narrow(&mut m, 0, old); } self.unsynced[page - 1] = Some(m);"))
d("I39",r(I,W,US,"if self.unsynced[page - 1].is_none() { self.unsynced[page - 1] = Some(words.clone()); }"))
d("I40",r(F,"image_into",".zip(words)",".zip(words.iter().take(WORDS_PER_PAGE - 1))"))
d("I41",r(F,"image_into","&page.to_le_bytes()","&1u64.to_le_bytes()"))
d("I42",r(I,W,"at: page as u64 * PAGE as u64","at: (if page > 1 { 1usize } else { page }) as u64 * PAGE as u64"))
d("I43",r(F,"image_into","seal(image);",""))
d("I44",r(I,W,"let mut writes = Vec::new();","self.syncing = no_records(self.syncing.len());\n        let mut writes = Vec::new();"))
d("I45",r(I,W,NC,"*covered = words.clone();"))
d("I46",r(I,W,"let words = words_at(&self.bits, from);","let mut words = words_at(&self.bits, from); let dur = words_at(&self.durable, from); widen(&mut words, 0, &dur);"))
d("I92",r(I,W,ND,"narrow(&mut self.durable, 0, &words);"))
S="sync_begin"; SW="core::mem::swap(&mut self.unsynced, &mut self.syncing);"; RF="if self.running || self.begun == u64::MAX {"
d("I47",r(I,S,RF,"if self.begun == u64::MAX {"),r(I,S,SW,"if self.running { self.syncing = no_records(self.syncing.len()); }\n        "+SW))
d("I48",r(I,S,SW,SW+"\n        self.unsynced = self.syncing.clone();"))
d("I49",r(I,S,SW,SW+"\n        let mut p: usize = 1;\n        while p < self.dirty.len() decreases self.dirty.len() - p {\n            if self.dirty[p] { self.syncing[p - 1] = Some(words_at(&self.bits, (p - 1) * WORDS_PER_PAGE)); }\n            p += 1;\n        }"))
d("I50",r(I,S,SW,SW+"\n        self.syncing = no_records(self.syncing.len());"))
Y="synced"; WD="widen(&mut self.durable, page * WORDS_PER_PAGE, words);"; NN="self.syncing[page] = None;"; RN="self.running = false;\n        proof"
d("I51",r(I,Y,WD,""))
d("I52",r(I,Y,"if ok {","if true {"))
d("I53",r(I,Y,WD,"let now = words_at(&self.bits, page * WORDS_PER_PAGE); widen(&mut self.durable, page * WORDS_PER_PAGE, &now);"))
d("I54",clone(I,"widen","widen_d","synced",[("bits[from + i] |= words[i];","bits[from + i] = words[i];")],"widen("))
d("I55",r(I,Y,"let mut page: usize = 0;","let mut page: usize = 0;\n        let mut taken: bool = false;"),r(I,Y,WD,"if !taken { "+WD+" taken = true; }"))
d("I56",r(I,Y,"if ok {","if ok {\n                if let Some(later) = &self.unsynced[page] { widen(&mut self.durable, page * WORDS_PER_PAGE, later); }"))
d("I57",r(I,Y,NN,"if !ok { if let Some(w) = &self.syncing[page] { self.unsynced[page] = Some(w.clone()); } }\n            "+NN))
d("I58",r(I,Y,NN,"if ok { "+NN+" }"),r(I,Y,RN,"self.running = !ok;\n        proof"))
d("I59",r(I,Y,RN,"if ok { self.dirty = vec![false; self.dirty.len()]; }\n        "+RN))
d("I60",r(I,Y,RN,"if ok { self.unsynced = no_records(self.unsynced.len()); }\n        "+RN))
d("I61",r(I,Y,RN,"if !ok { self.durable = vec![0; self.durable.len()]; }\n        "+RN))
d("I93",r(I,Y,WD,"widen(&mut self.durable, 0, words);"))
d("I62",r(I,"commit","mark(&mut self.dirty, 0);",""))
d("I63",r(I,"commit","self.base = Some(base);","if self.base.is_none() { self.base = Some(base); }"))
d("I64",r(I,"commit","mark(&mut self.dirty, 0);","mark(&mut self.dirty, 0);\n        self.bits = vec![0; self.bits.len()];"))
C="clear"; CH="if !changed(first, count) {"; TK="take(&mut self.bits, region);"
d("I65",r(I,C,CH,"if true {"))
d("I66",r(I,C,CH,"if changed(first, count) {"))
d("I67",r(I,C,MK,""))
d("I68",r(I,C,TK,TK+"\n                    take(&mut self.durable, region);"))
d("I69",r(I,C,"changed(first, count)","changed(first, 1)"))
d("I70",r(I,C,"changed(first, count)","changed(first + count - 1, 1)"))
d("I71",r(I,C,"                    proof { pages_insert(gone, region as int); }\n                }\n","                    proof { pages_insert(gone, region as int); }\n                } else {\n                    region = regions - 1;\n                }\n"))
d("I72",r(I,C,TK,""))
d("I73",r(I,C,MK,"mark(&mut self.dirty, 1);"))
d("I74",r(I,C,"cleared += 1;","cleared = 1;"))
d("I75",clone(I,"take","take_d","clear",[("bits[word] &= !bit;","bits[word] = 0;")],"take("))
d("I76",r(I,C,"if is_set(&self.bits, region) {","if is_set(&self.durable, region) {"))
d("I77",r(I,"kept_by","mark(&mut self.dirty, 0);",""))
d("I78",r(I,"kept_by","self.token = token;","self.token = token;\n        self.base = None;"))
d("I80",r(F,"trust","if found != Some(self.token) {","if false {"))
d("I81",r(F,"trust","if self.base.is_none() {","if false {"))
d("I82",r(F,"trust","if found != Some(self.token) {","if found.is_some_and(|f| f != self.token) {"))
d("I83",r(F,"read","if !whole(bits) {","if false {"))
d("I84",r(F,"read","!= p {","!= p && p == 0 {"))
d("I85",r(I,"found","durable: bits.clone(),","durable: vec![0; bits.len()],"))
d("I86",r(F,"read","words.push(u64::from_le_bytes(eight));","words.push(if words.len() % WORDS_PER_PAGE == WORDS_PER_PAGE - 1 { 0 } else { u64::from_le_bytes(eight) });"))
d("I87",r(F,"read","if !whole(header) {","if false {"))
d("I88",r(F,"read","if header[16..32] != shape.identity {","if false {"))
d("I89",r(F,"read","let bits = page(p);","if p > 1 { words.resize(words.len() + WORDS_PER_PAGE, 0); continue; }\n            let bits = page(p);"))
PL="(region / PER_PAGE) as usize * WORDS_PER_PAGE + (within / 64) as usize"
d("I90",r(I,"place",PL,"(region / 64) as usize"))
d("I91",r(I,"place",PL,"(within / 64) as usize"))
d("I94",r(I,W,"words_at(&self.bits, from)","words_at(&self.bits, 0)"))
d("I97",r(F,"header_into","image[64] = 1;",""))
d("I98",r(F,"header_into","&base.group.to_le_bytes()","&base.number.to_le_bytes()"))

# ---------------- token
ANY="let mut any = false;\n        let mut p: usize = 0;\n        while p < self.{v}.len() decreases self.{v}.len() - p {{ if self.{v}[p].is_some() {{ any = true; }} p += 1; }}\n        "
d("T01",r(I,S,RF,"if self.begun == u64::MAX {"),r(I,S,SW,"let mut p: usize = 0;\n        while p < self.unsynced.len() decreases self.unsynced.len() - p {\n            if let Some(w) = &self.unsynced[p] { self.syncing[p] = Some(w.clone()); }\n            self.unsynced[p] = None;\n            p += 1;\n        }"))
d("T02",r(I,S,"return None;","self.unsynced = no_records(self.unsynced.len());\n            return None;"))
d("T03",r(I,S,RF,"if self.running { return Some(SyncToken { map: self.token, id: self.begun }); }\n        "+RF))
d("T04",r(I,S,RF,"if true {"))
d("T05",r(I,S,"self.begun += 1;",""))
d("T06",r(I,S,RF,"if self.running {"),r(I,S,"self.begun += 1;","self.begun = self.begun.wrapping_add(1);"))
d("T07",r(I,S,"map: self.token, id","map: [0; 16], id"))
d("T08",r(I,S,SW,ANY.format(v="unsynced")+SW),r(I,S,"self.running = true;","self.running = any;"))
d("T09",r(I,Y,"token.id == self.begun && ",""))
d("T10",r(I,Y," && same(&token.map, &self.token)",""))
d("T10b",clone(I,"same","same_d","synced",[("while i < 16\n","while i < 8\n")],"same("))
d("T11",r(I,Y,"if !(self.running && token.id == self.begun && same(&token.map, &self.token)) {","if !self.running { return; }\n        self.running = false;\n        if !(token.id == self.begun && same(&token.map, &self.token)) {"),
        r(I,Y,"let mut page: usize = 0;","self.running = true;\n        let mut page: usize = 0;"))
d("T12",r(I,Y,"let mut page: usize = 0;",ANY.format(v="syncing")+"let mut page: usize = 0;"),r(I,Y,RN,"self.running = !any;\n        proof"))
d("T13",r(I,W,"let mut writes = Vec::new();","self.begun = 0;\n        let mut writes = Vec::new();"))
heads={"set":"let regions = self.shape.regions_of(first, count);","clear":"let regions = self.shape.regions();","commit":"self.base = Some(base);"}
for k,fn in zip("abc",heads):
    d("T14"+k+"-counter",r(I,fn,heads[fn],"self.begun = 0;\n        "+heads[fn]))
    d("T14"+k+"-ends",r(I,fn,heads[fn],"self.running = false;\n        "+heads[fn]))
d("T15a",r(I,"kept_by","mark(&mut self.dirty, page);",""))
d("T15b",r(I,"kept_by","if any_named(words) {","widen(&mut self.durable, (page - 1) * WORDS_PER_PAGE, words);\n                if any_named(words) {"))
d("T16",r(I,None,"#[derive(Debug)]\npub struct SyncToken","#[derive(Debug, Clone)]\npub struct SyncToken"))
d("T17a",r(I,None,"    id: u64,\n}","    pub id: u64,\n}"))
d("T17b",r(I,None,"    map: [u8; 16],\n    /// The number","    pub map: [u8; 16],\n    /// The number"))
d("T17c",r(I,None,"#[derive(Debug)]\npub struct SyncToken","#[derive(Debug, Default)]\npub struct SyncToken"))
d("T17d",r(I,None,"impl IntentMap {\n    /// A new map","impl SyncToken {\n    /// forged\n    pub fn forge(map: [u8; 16], id: u64) -> Self { Self { map, id } }\n}\n\nimpl IntentMap {\n    /// A new map"))
d("T18",r(I,None,"pub fn synced(&mut self, token: SyncToken, ok: bool)","pub fn synced(&mut self, token: &SyncToken, ok: bool)"),
        r(I,None,"final(self)@ == old(self)@.synced(token, ok),","final(self)@ == old(self)@.synced(*token, ok),"),
        r(I,Y,"synced_until(old(self), page as int, ok)","synced_until(old(self), page as int, ok)"),
        r(I,Y,"assert(self@ =~~= old(self)@.synced(token, ok));","assert(self@ =~~= old(self)@.synced(*token, ok));"),
        r(L.replace("state/maps.rs","intent.rs"),"synced","self.map.synced(token, ok);","self.map.synced(&token, ok);"))
d("T19",r(I,None,"#[derive(Debug)]\npub struct IntentMap","#[derive(Debug, Clone)]\npub struct IntentMap"))
d("T20a",r(I,None,'    #[must_use = "without a token no sync has begun"]\n',""))
d("T20b",r(I,None,'#[must_use = "a sync ends only when its token comes back: pass it to `IntentMap::synced`"]\n',""))
d("T21",r(I,"kept_by","self.syncing = no_records(self.syncing.len());\n        self.running = false;",""))

# ---------------- run
def run(cmd,cwd,env,timeout):
    import signal, tempfile
    with tempfile.TemporaryFile("w+") as o, tempfile.TemporaryFile("w+") as e:
        p=subprocess.Popen(cmd,cwd=cwd,env=env,stdout=o,stderr=e,start_new_session=True)
        try: rc=p.wait(timeout)
        except subprocess.TimeoutExpired:
            os.killpg(p.pid,signal.SIGKILL); p.wait(); rc=124
        o.seek(0); e.seek(0); return rc,o.read(),e.read()+("TIMEOUT" if rc==124 else "")

def prove(root,env):
    sys.path.insert(0,os.path.join(root,"scripts/ci")); import verus_report as vr
    v=env["VERUS_DIR"]; e=dict(env,PATH=v+":"+env["PATH"],RUSTUP_TOOLCHAIN=env["VERUS_RUST"])
    os.utime(os.path.join(root,"crates/skyzfs-proved/src/lib.rs"))
    rc,out,err=run(["cargo","verus","focus","--locked","--target-dir",env["VTARGET"],"-p","skyzfs-proved","--",
        "--no-cheating","--no-external-by-default","--time-expanded","--output-json","--multiple-errors","8"],root,e,600)
    rep=vr.parse(out)
    failed=sorted({n for _,n,ok in vr.functions(rep) if not ok}) if rep and "smt" in rep.get("times-ms",{}) else []
    kinds=sorted({l.split(": ",1)[1][:70] for l in err.splitlines() if l.startswith("error") and ": " in l
                  and "aborting" not in l and "could not compile" not in l and "process didn" not in l})
    res=rep["verification-results"] if rep else {}
    if rep and res.get("success") and rc==0: verdict="accepted"
    elif failed: verdict="rejected"
    else: verdict="no-proof-run"
    return verdict,failed,kinds,err

def tests(root,env,pkg,extra):
    rc,out,err=run(["cargo","test","--locked","--no-fail-fast","-p",pkg]+extra,root,env,700)
    failed=[]
    for l in out.splitlines():
        m=re.match(r"test (.+) \.\.\. FAILED",l)
        if m: failed.append(m.group(1))
    built="could not compile" not in err
    hung=re.findall(r"^test (.+) has been running for over",out,re.M)
    if rc==124: return "timeout",failed+["HUNG "+h for h in hung],""
    if rc==0: return "pass",[],""
    if failed: return "fail",failed,""
    return ("compile-error" if not built else "other"),[],err[-3000:]

def main():
    root,outdir=sys.argv[1],sys.argv[2]; ids=sys.argv[3:] or list(D)
    env=dict(os.environ)
    os.makedirs(outdir+"/logs",exist_ok=True)
    for id in ids:
        saved={}; t0=time.time(); res={"id":id}
        try:
            apply(root,D[id],saved)
            diff=subprocess.run(["git","diff"],cwd=root,capture_output=True,text=True).stdout
            open(f"{outdir}/logs/{id}.patch","w").write(diff)
            if not diff: res["error"]="empty diff"
            files={o[1] for o in D[id]}
            if files=={L} or files=={F}: res["proof"]="no-theorem"
            else:
                res["proof"],res["failed_fns"],res["errors"],err=prove(root,env)
                open(f"{outdir}/logs/{id}.verus","w").write(err)
            # tests: where no theorem rejects it
            if res["proof"]!="rejected":
                st,f,tail=tests(root,env,"skyzfs-proved",[])
                res["proved_tests"]=st; res["failing"]=f
                if tail: res["tail_proved"]=tail
                st2,f2,tail=tests(root,env,"skyzfs-local",[])
                res["local_tests"]=st2; res["failing"]+=f2
                if tail: res["tail_local"]=tail
        except AssertionError as e:
            res["error"]="port: %r"%(e,)
        finally:
            for p,t in saved.items(): open(p,"w").write(t)
        res["secs"]=round(time.time()-t0)
        with open(outdir+"/results.jsonl","a") as f: f.write(json.dumps(res)+"\n")
        print(id,res.get("proof"),res.get("error",""),res.get("failing",[])[:2],res["secs"],flush=True)
if __name__=="__main__": main()
