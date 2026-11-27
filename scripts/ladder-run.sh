#!/usr/bin/env bash
# Drive one prompt through the live Phoenix API with paced retries around
# free-tier rate limits. Prints the tool timeline + final assistant reply.
# Usage: ./scripts/ladder-run.sh "TITLE" "PROMPT" [MAX_WAIT_SECS]
set -uo pipefail
. "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/phoenix-endpoints.sh"
BASE="${BASE:-$(phoenix_url)}"
TITLE="$1"; PROMPT="$2"; MAXWAIT="${3:-300}"
ATTEMPTS=5; GAP=75
for i in $(seq 1 $ATTEMPTS); do
  TID=$(curl -s -X POST "$BASE/api/threads" -H 'content-type: application/json' \
    -d "{\"title\":$(node -e "console.log(JSON.stringify(process.argv[1]))" "$TITLE")}" \
    | node -e "let d='';process.stdin.on('data',c=>d+=c).on('end',()=>{try{console.log(JSON.parse(d).id)}catch(e){console.log('')}})")
  [ -z "$TID" ] && { echo "thread creation failed"; exit 2; }
  curl -s -N --max-time "$MAXWAIT" -X POST "$BASE/api/threads/$TID/runs/stream" \
    -H 'content-type: application/json' \
    -d "{\"content\":$(node -e "console.log(JSON.stringify(process.argv[1]))" "$PROMPT")}" > /tmp/ladder.sse 2>&1
  if grep -qE 'rate limited|circuit breaker' /tmp/ladder.sse; then
    echo "[throttled attempt $i — sleeping ${GAP}s]"
    sleep "$GAP"
  else
    break
  fi
done
echo "THREAD $TID"
node -e '
let s="";process.stdin.on("data",c=>s+=c).on("end",()=>{
  let ok=0,err=0;let text="";
  for(const line of s.split("\n")){
    if(!line.startsWith("data: ")) continue;
    try{const j=JSON.parse(line.slice(6));
      if(j.type==="tool_call_started") console.log("START",j.tool,JSON.stringify(j.arguments||{}).slice(0,120));
      if(j.type==="tool_call_completed"){j.is_error?err++:ok++;console.log((j.is_error?"ERR   ":"OK    ")+j.tool,String(j.output||"").slice(0,120));}
      if(j.type==="text_delta"&&j.text) text+=j.text;
      if(j.type==="error") console.log("RUN-ERROR:",j.message);
      if(j.type==="completed") console.log("RUN COMPLETED — tools ok:"+ok+" err:"+err);
    }catch(e){}
  }
  if(text.trim()) console.log("REPLY:", text.trim().slice(0,500));
})' < /tmp/ladder.sse
echo "THREAD_ID=$TID"
