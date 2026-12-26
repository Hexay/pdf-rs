#!/bin/sh
# CPU profile of pdfminer_rs on Linux: tools/profile.sh PYTHON API SECONDS PDF...
# API: text, pages, xml (pdfminer_rs.pdfminer) or a pdfplumber Page method such as extract_words.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
python=$1 api=$2 seconds=$3
shift 3
export PYTHONPATH="$root/python"
perf record -q -F 499 -g --call-graph fp -o /tmp/pdfminer-rs-perf.data -- "$python" - "$api" "$seconds" "$@" <<'EOF'
import io, sys, time
api, seconds, *paths = sys.argv[1:]
if api in ("text", "pages", "xml"):
    from pdfminer_rs import pdfminer as lib
else:
    from pdfminer_rs import pdfplumber as lib
spent = dict.fromkeys(paths, 0.0)
runs = dict.fromkeys(paths, 0)
while sum(spent.values()) < float(seconds):
    for path in paths:
        start = time.process_time()
        if api == "text":
            lib.extract_text(path)
        elif api == "pages":
            for _ in lib.extract_pages(path):
                pass
        elif api == "xml":
            with open(path, "rb") as f:
                lib.extract_text_to_fp(f, io.BytesIO(), output_type="xml", codec="utf-8")
        else:
            with lib.open(path) as pdf:
                for page in pdf.pages:
                    getattr(page, api)()
                    page.close()
        spent[path] += time.process_time() - start
        runs[path] += 1
for path in paths:
    print(f"{spent[path] / runs[path] * 1000:9.1f} ms  {path.rsplit('/', 1)[-1]}")
print(lib.stats())
EOF
perf report -i /tmp/pdfminer-rs-perf.data --no-children -g none --percent-limit 0.7 --stdio 2>/dev/null | grep -v '^#' | grep -v '^$' | cut -c1-170
