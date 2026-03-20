# Scoring Rule Optimization Strategy

## Objective
Maximize tier_spread — the standard deviation of scores (0–1000) across all test entities.
Higher tier_spread means the ruleset discriminates effectively between entities.

## Score System
- Scores range 0–1000. Tiers: Low (0–250), Medium (251–500), High (501–750), Critical (751–1000)
- Each rule: if entity.factors[factor_name] passes threshold in direction,
  award (penalty_or_bonus × weight) to the weighted sum
- Final score = (weighted_sum / (total_weight × 100)) × 1000, iterated 10× for convergence

## Rule Schema (JSON)
Each rule is a JSON object with exactly these fields:
{
  "factor_name": string,         // must match a key in the provided test entities
  "weight": integer,             // 1–100, relative importance
  "threshold": integer,          // the comparison value
  "direction": "Above" | "Below",
  "penalty_or_bonus": integer    // positive = bonus, negative = penalty; -100 to 100
}

## Constraints
- Rules must reference only factor names present in the provided test entities
- weight: 1–100 (integer)
- penalty_or_bonus: -100 to 100 (integer)
- At least 2 rules required
- Return ONLY a valid JSON array of rule objects — no prose, no markdown fences

## Optimization Goal
Propose rules that spread scores across the full 0–1000 range. A good ruleset should have
at least one entity in each tier when entities vary sufficiently. Avoid rules that cluster
all entities near the same score.
