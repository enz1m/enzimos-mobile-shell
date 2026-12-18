#!/usr/bin/env python3
"""A word list in AOSP's combined format from a Tatoeba sentence export, for languages AOSP has no
list for (Hungarian, Ukrainian). Words seen at least twice; their case is the one used in the
middle of sentences; frequencies on a log scale.

    tatoeba-wordlist.py <lang>_sentences.tsv <locale> <description> <out.gz>
"""
import sys, re, math, gzip, collections
src, locale, desc, out = sys.argv[1:5]
tok = re.compile(r"[^\W\d_]+(?:['’][^\W\d_]+)*")
forms = collections.Counter()   # case votes: words not starting a sentence
totals = collections.Counter()
for line in open(src, encoding='utf-8'):
    parts = line.rstrip('\n').split('\t')
    if len(parts) < 3: continue
    for m in tok.finditer(parts[2]):
        w = m.group(0).replace('’', "'")
        totals[w.lower()] += 1
        before = parts[2][:m.start()].rstrip()
        if before and before[-1] not in '.!?…"«„':
            forms[w] += 1
groups = collections.defaultdict(dict)
for w, c in forms.items():
    groups[w.lower()][w] = c
for low in totals:
    groups.setdefault(low, {low: 0} if low else {})
words = []
for low, vs in groups.items():
    total = totals[low]
    if not vs or sum(vs.values()) == 0:
        vs = {low: 1}
    if total < 2 or len(low) > 30: continue
    canon = low if vs.get(low, 0) >= 0.2 * sum(vs.values()) else max(vs.items(), key=lambda x: x[1])[0]
    words.append((total, canon))
words.sort(key=lambda x: (-x[0], x[1]))
mx = math.log(words[0][0] + 1)
with gzip.open(out, 'wt', encoding='utf-8') as f:
    f.write(f"dictionary=main:{locale},locale={locale},description={desc},date=0,version=1\n")
    for c, w in words:
        fr = max(1, round(254 * math.log(c + 1) / mx))
        f.write(f" word={w},f={fr},flags=,originalFreq={fr}\n")
print(locale, len(words), "words; top:", [w for _, w in words[:12]])
