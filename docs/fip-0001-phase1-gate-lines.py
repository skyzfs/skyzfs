#!/usr/bin/env python3
"""Lines of spec+proof per product line (FIP-0001 §6). Usage: count_lines.py crates/skyzfs-proved/src [-v]
Blank and comment lines are not counted. format.rs is not counted. product = exec lines of a `fn` item
(signature and body) that has a theorem. proof+spec = all code lines of spec.rs and proof.rs, plus, inside the
exec files, spec/proof fns, requires/ensures/invariant/decreases clauses, proof{} blocks, assert, let ghost, ghost
assignments and verifier attributes. other = use/mod/const/struct/trait/impl lines (in neither, by default)."""
import re,sys
root=sys.argv[1]
def code(path):
    out=[]
    for n,l in enumerate(open(path),1):
        s=l.strip()
        if s and not s.startswith("//"): out.append((n,l.rstrip("\n")))
    return out
def ind(l): return len(l)-len(l.lstrip())
tot={"spec/proof":0,"product":0,"other":0}; per={}
def block_end(L,i,i0):
    "index of the line closing a braced item that starts at i with indent i0"
    if L[i][1].count("{")==L[i][1].count("}") and L[i][1].rstrip().endswith(("}",";")): return i
    j=i+1
    while not (ind(L[j][1])==i0 and L[j][1].strip().startswith("}")): j+=1
    return j
for f in ["maps.rs","intent.rs","region.rs","lib.rs","maps/spec.rs","maps/proof.rs","intent/spec.rs","intent/proof.rs"]:
    L=code(f"{root}/{f}"); cls=["other"]*len(L)
    if "/" in f: cls=["spec/proof"]*len(L)
    else:
        i=0
        while i<len(L):
            l=L[i][1]; s=l.strip()
            if "verifier::" in s: cls[i]="spec/proof"; i+=1; continue
            m=re.match(r'(pub(\([a-z]+\))?\s+)?(open(\([a-z]+\))?\s+)?((spec|proof)\s+)?fn\s',s)
            if not m: i+=1; continue
            i0=ind(l)
            # where the signature ends
            clause=False; j=i; decl=False; one=False
            while True:
                t=L[j][1]; u=t.strip()
                if re.match(r'(requires|ensures|decreases)\b',u): clause=True
                if t.count("{")>0 and t.count("{")==t.count("}") and u.endswith("}") and j==i: one=True; break
                if ind(t)==i0 and u=="{": break
                if not clause and u.endswith("{"): break
                if u.endswith(";") and (not clause or ind(L[j+1][1])<=i0 if j+1<len(L) else True): decl=True; break
                j+=1
            if one or decl: end=j
            else:
                end=j+1
                while not (ind(L[end][1])==i0 and L[end][1].strip().startswith("}")): end+=1
            if m.group(6): 
                for k in range(i,end+1): cls[k]="spec/proof"
                i=end+1; continue
            for k in range(i,end+1): cls[k]="product"
            # signature clauses
            inclause=False
            for k in range(i,j+1):
                t=L[k][1].strip()
                if re.match(r'(requires|ensures|decreases)\b',t): inclause=True
                if inclause and t!="{": cls[k]="spec/proof"
            if decl and f=="region.rs":
                pass
            # body
            k=j+1
            while k<end:
                t=L[k][1]; s2=t.strip()
                if re.match(r'(invariant(_except_break)?|decreases|ensures)\b',s2):
                    while L[k][1].strip()!="{": cls[k]="spec/proof"; k+=1
                    k+=1; continue
                if re.match(r'(proof\s*\{|assert\b|assert\(|assert forall|let ghost|let ghost mut)',s2) or re.match(r'proof\b',s2):
                    depth=0; q=k
                    while True:
                        u=L[q][1]; depth+=sum(u.count(c) for c in "({[")-sum(u.count(c) for c in ")}]"); cls[q]="spec/proof"
                        if depth<=0 and (u.rstrip().endswith((";","}"))): break
                        q+=1
                    k=q+1; continue
                k+=1
            i=end+1
    c={"spec/proof":0,"product":0,"other":0}
    for (n,l),k in zip(L,cls):
        c[k]+=1
        if "-v" in sys.argv and "/" not in f: print(f"{f}:{n}:{k[:4]}: {l}")
    per[f]=c
    for k in tot: tot[k]+=c[k]
for f,c in per.items(): print(f,c)
print("total",tot)
p,q,o=tot["product"],tot["spec/proof"],tot["other"]
print("ratio (product = theorem fns)          %d/%d = %.2f"%(q,p,q/p))
print("ratio (other lines counted as product) %d/%d = %.2f"%(q,p+o,q/(p+o)))
