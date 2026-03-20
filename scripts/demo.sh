#!/bin/bash
# AutoResearch Demo — shows how LLM-driven optimization improves the scoring engine
# Usage: PROVIDER=gemini bash scripts/demo.sh
# Requires: ANTHROPIC_API_KEY or GEMINI_API_KEY in .env or environment
set -euo pipefail

PROJECT_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$PROJECT_ROOT"

API_URL="${API_URL:-http://localhost:3001}"
PROVIDER="${PROVIDER:-gemini}"

# ── Colors ──────────────────────────────────────────────────────────────────
GREEN='\033[0;32m'
CYAN='\033[0;36m'
YELLOW='\033[1;33m'
MAGENTA='\033[0;35m'
BOLD='\033[1m'
DIM='\033[2m'
RESET='\033[0m'

step() { echo -e "\n${CYAN}${BOLD}▸ $1${RESET}"; }
info() { echo -e "  ${DIM}$1${RESET}"; }
ok()   { echo -e "  ${GREEN}✓ $1${RESET}"; }
warn() { echo -e "  ${YELLOW}⚠ $1${RESET}"; }

# ── Banner ──────────────────────────────────────────────────────────────────
clear
echo ""
echo -e "${MAGENTA}${BOLD}  ┌──────────────────────────────────────────────────┐${RESET}"
echo -e "${MAGENTA}${BOLD}  │     Stylus Scoring Engine — AutoResearch Demo    │${RESET}"
echo -e "${MAGENTA}${BOLD}  │  LLM-driven rule optimization + onchain verify  │${RESET}"
echo -e "${MAGENTA}${BOLD}  └──────────────────────────────────────────────────┘${RESET}"
echo ""
sleep 1

# ── Step 1: Start API server ─────────────────────────────────────────────
step "Step 1/5: Start Axum API server"
rm -f "$PROJECT_ROOT/api/scoring.db"

# Kill any leftover process on the API port
lsof -ti :3001 2>/dev/null | xargs kill -9 2>/dev/null || true
sleep 1

# Check if API is already running
if curl -s "$API_URL/health" > /dev/null 2>&1; then
  ok "API already running on $API_URL"
  API_PID=""
else
  info "Building and starting API server..."
  (cd "$PROJECT_ROOT/api" && cargo run 2>&1 | tee /tmp/scoring-api.log) &
  API_PID=$!
  # Wait for API to be ready (up to 60s for first build)
  for i in $(seq 1 60); do
    if curl -s "$API_URL/health" > /dev/null 2>&1; then
      break
    fi
    sleep 1
  done
  if ! curl -s "$API_URL/health" > /dev/null 2>&1; then
    warn "API failed to start. Build log:"
    cat /tmp/scoring-api.log 2>/dev/null | tail -20
    kill $API_PID 2>/dev/null || true
    exit 1
  fi
  ok "API listening on $API_URL"
fi
sleep 1

# ── Step 2: Seed initial rules ───────────────────────────────────────────
step "Step 2/5: Seed initial scoring rules"
FACTORS=("revenue" "employees" "debt_ratio" "market_cap" "growth_rate")
WEIGHTS=(30 20 40 25 35)
THRESHOLDS=(50000 100 70 500000 15)
DIRECTIONS=("Above" "Above" "Below" "Above" "Above")
BONUSES=(60 40 -50 55 70)

for i in "${!FACTORS[@]}"; do
  curl -s -X POST "$API_URL/rules" \
    -H 'Content-Type: application/json' \
    -d "{\"factor_name\":\"${FACTORS[$i]}\",\"weight\":${WEIGHTS[$i]},\"threshold\":${THRESHOLDS[$i]},\"direction\":\"${DIRECTIONS[$i]}\",\"penalty_or_bonus\":${BONUSES[$i]}}" > /dev/null
  info "Rule: ${FACTORS[$i]} (weight=${WEIGHTS[$i]}, threshold=${THRESHOLDS[$i]}, ${DIRECTIONS[$i]}, bonus=${BONUSES[$i]})"
done
ok "${#FACTORS[@]} rules seeded"
sleep 1

# ── Step 3: Show current rules ───────────────────────────────────────────
step "Step 3/5: Display current rules (before optimization)"
curl -s "$API_URL/rules" | python3 -c "
import sys, json
rules = json.load(sys.stdin)
print(f'  {\"Factor\":15s}  {\"Weight\":>6}  {\"Threshold\":>9}  {\"Dir\":>5}  {\"Bonus\":>5}')
print(f'  {\"─\"*15}  {\"─\"*6}  {\"─\"*9}  {\"─\"*5}  {\"─\"*5}')
for r in rules:
    d = r['direction']
    if isinstance(d, dict):
        d = list(d.keys())[0] if d else '?'
    print(f'  {r[\"factor_name\"]:15s}  {r[\"weight\"]:>6}  {r[\"threshold\"]:>9}  {d:>5}  {r[\"penalty_or_bonus\"]:>5}')
" 2>/dev/null
ok "Initial rules displayed"
sleep 1

# ── Step 4: Run AutoResearch ─────────────────────────────────────────────
step "Step 4/5: Run AutoResearch — LLM optimizes rules (3 iterations)"
info "Provider: $PROVIDER"
info "Fitness metric: tier_spread (stddev of scores across test entities)"
info "Goal: maximize score spread across Low/Medium/High/Critical tiers"
echo ""
info "Sending 4 diverse test entities to the optimization loop..."
echo ""

RESEARCH_RESULT=$(curl -s --max-time 120 -X POST "$API_URL/research" \
  -H 'Content-Type: application/json' \
  -d "{
  \"test_entities\": [
    {\"factors\":{\"revenue\":90000,\"employees\":500,\"debt_ratio\":20,\"market_cap\":2000000,\"growth_rate\":45}},
    {\"factors\":{\"revenue\":60000,\"employees\":5000,\"debt_ratio\":60,\"market_cap\":800000,\"growth_rate\":8}},
    {\"factors\":{\"revenue\":15000,\"employees\":30,\"debt_ratio\":95,\"market_cap\":50000,\"growth_rate\":2}},
    {\"factors\":{\"revenue\":120000,\"employees\":200,\"debt_ratio\":40,\"market_cap\":5000000,\"growth_rate\":30}}
  ],
  \"correlations\": [
    {\"factor_a\":\"revenue\",\"factor_b\":\"market_cap\",\"weight\":20},
    {\"factor_a\":\"debt_ratio\",\"factor_b\":\"growth_rate\",\"weight\":15}
  ],
  \"iterations\": 3,
  \"provider\": \"$PROVIDER\"
}")

echo "$RESEARCH_RESULT" | python3 -c "
import sys, json
data = json.load(sys.stdin)
if isinstance(data, dict) and 'error' in data:
    print(f'  ERROR: {data[\"error\"]}')
    sys.exit(1)
print(f'  {\"#\":>3}  {\"Status\":>10}  {\"tier_spread\":>12}  Description')
print(f'  {\"─\"*3}  {\"─\"*10}  {\"─\"*12}  {\"─\"*40}')
for exp in data:
    print(f'  {exp[\"id\"]:>3}  {exp[\"status\"]:>10}  {exp[\"metric\"]:>12.4f}  {exp[\"description\"]}')
" 2>/dev/null || {
  warn "Research returned unexpected format. Raw response:"
  echo "  $RESEARCH_RESULT" | head -5
}

ok "AutoResearch complete"
sleep 1

# ── Step 5: Show optimized rules ─────────────────────────────────────────
step "Step 5/5: Display optimized rules (after AutoResearch)"
curl -s "$API_URL/rules" | python3 -c "
import sys, json
rules = json.load(sys.stdin)
print(f'  {\"Factor\":15s}  {\"Weight\":>6}  {\"Threshold\":>9}  {\"Dir\":>5}  {\"Bonus\":>5}')
print(f'  {\"─\"*15}  {\"─\"*6}  {\"─\"*9}  {\"─\"*5}  {\"─\"*5}')
for r in rules:
    d = r['direction']
    if isinstance(d, dict):
        d = list(d.keys())[0] if d else '?'
    print(f'  {r[\"factor_name\"]:15s}  {r[\"weight\"]:>6}  {r[\"threshold\"]:>9}  {d:>5}  {r[\"penalty_or_bonus\"]:>5}')
" 2>/dev/null
ok "Optimized rules displayed"

# ── Summary ──────────────────────────────────────────────────────────────
echo ""
echo -e "${GREEN}${BOLD}  ✓ Demo complete!${RESET}"
echo -e "  ${DIM}AutoResearch used $PROVIDER to iteratively optimize scoring rules.${RESET}"
echo -e "  ${DIM}Rules were evaluated against 4 test entities using tier_spread metric.${RESET}"
echo -e "  ${DIM}Only improvements were kept — each iteration builds on the last.${RESET}"
echo ""

# Cleanup
if [ -n "${API_PID:-}" ]; then
  kill $API_PID 2>/dev/null || true
fi
