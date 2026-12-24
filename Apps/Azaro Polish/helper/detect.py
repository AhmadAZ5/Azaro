"""Azaro Polish model helper. One JSON request per stdin line: {"doc": str, "chunks": [str]} -> {"ai": p, "chunks": [p]}.
Vanguard + GPTHero's fitted trees (MIT, see NOTICE) averaged with desklib. Offline."""
import json, os, re, sys
os.environ.setdefault("HF_HUB_OFFLINE", "1")
import numpy as np, torch
from huggingface_hub import snapshot_download
from safetensors.torch import load_file
from transformers import AutoConfig, AutoModel, AutoModelForSequenceClassification, AutoTokenizer

DEV = "cuda" if torch.cuda.is_available() else "cpu"
STOP = set("the a an and or but of to in on at for with by from as is are was were be been it this that these those he she they we you i not no so if then than there here which who what when where how".split())

def load(name):
    path = snapshot_download(name, allow_patterns=["*.json", "*.safetensors", "*.txt", "*.model"])
    tok = AutoTokenizer.from_pretrained(path)
    if name.startswith("desklib"):
        base = AutoModel.from_config(AutoConfig.from_pretrained(path))
        sd = load_file(path + "/model.safetensors")
        base.load_state_dict({k[6:]: v for k, v in sd.items() if k.startswith("model.")})
        head = torch.nn.Linear(base.config.hidden_size, 1)
        head.load_state_dict({k[11:]: v for k, v in sd.items() if k.startswith("classifier.")})
        base.float().to(DEV).eval(); head.float().to(DEV)
        def run(x):
            hid = base(**x)[0]; m = x["attention_mask"].unsqueeze(-1)
            return head((hid * m).sum(1) / m.sum(1))[:, 0]
        return tok, run, 768
    model = AutoModelForSequenceClassification.from_pretrained(path, dtype=torch.float32).to(DEV).eval()
    return tok, lambda x: model(**x).logits[:, 0], 1024

def logits(m, texts):
    tok, run, n = m; out = []
    with torch.no_grad():
        for i in range(0, len(texts), 4):
            x = tok(texts[i:i+4], truncation=True, max_length=n, padding=True, return_tensors="pt")
            out += run({k: v.to(DEV) for k, v in x.items() if k in ("input_ids", "attention_mask")}).tolist()
    return np.array(out)

def style(t):
    w = re.findall(r"[A-Za-z']+", t); n = max(len(w), 1); low = [a.lower() for a in w]; head = low[:200]
    sl = np.array([len(s.split()) for s in re.split(r"[.!?]+\s+", t) if s.strip()] or [0])
    return [sl.mean(), sl.std(), np.mean([len(a) for a in w] or [0]), len(set(head)) / max(len(head), 1), t.count(",") / n,
            sum(len(a) > 7 for a in w) / n, sum("'" in a for a in w) / n, sum(a in ("i", "me", "my", "we", "our") for a in low) / n,
            sum(a in STOP for a in low) / n]

def trees(model, x):
    s = model["baseline"]
    for t in model["trees"]:
        i = 0
        while t["f"][i] >= 0:
            i = t["l"][i] if x[t["f"][i]] <= t["t"][i] else t["r"][i]
        s += t["v"][i]
    return float(np.interp(s, [p[0] for p in model["points"]], [p[1] for p in model["points"]]))

sigmoid = lambda z: 1 / (1 + np.exp(-z))

def main():
    out = sys.stdout; sys.stdout = sys.stderr  # library chatter must not break the protocol
    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "gpthero_trees.json"), encoding="utf-8") as f:
        gh = json.load(f)
    vg, dl = load("ShantanuT01/vanguard-ai-text-detector"), load("desklib/ai-text-detector-v1.01")
    for line in sys.stdin:
        try:
            req = json.loads(line)
            words = req["doc"].split()
            parts = [" ".join(words[i:i+300]) for i in range(0, len(words), 300)]
            if len(parts) > 1 and len(parts[-1].split()) < 60:
                last = parts.pop(); parts[-1] += " " + last
            v, d = logits(vg, parts), logits(dl, parts)
            per = [(trees(gh, [a] + style(t)) + float(sigmoid(b))) / 2 for t, a, b in zip(parts, v, d)]
            ai = float(np.average(per, weights=[len(t.split()) for t in parts]))
            ch = ((sigmoid(logits(vg, req["chunks"])) + sigmoid(logits(dl, req["chunks"]))) / 2).tolist() if req["chunks"] else []
            res = {"ai": ai, "chunks": ch}
        except Exception as e:
            res = {"error": f"{type(e).__name__}: {e}"}
        print(json.dumps(res), file=out, flush=True)

if __name__ == "__main__":
    main()
