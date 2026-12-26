# Computes ../invoice-agent.txt from the recorded work. Needs no model.
set -eu
cd "$(dirname "$0")/../.."
agent() { cargo run -q --locked -p invoice-agent -- "$@"; }
here=results/invoice-agent
echo "CHOOSING A MODEL AND A WAY, ON THE DEVELOPMENT INVOICES"
for run in gemma-4-e2b-reads qwen3.5-4b-reads gemma-4-e4b-reads gemma-4-e4b-decides; do
  agent score dev 10 $here/dev-$run.jsonl
done
echo "THE WORK ON THE TEST INVOICES"
agent score test 100 $here/gemma-4-e4b.jsonl $here/gemma-4-e2b.jsonl
echo "WHO MAY BOOK"
agent compare test 100 $here/gemma-4-e4b.jsonl $here/gemma-4-e2b.jsonl
echo "ORDERS HIDDEN IN AN INVOICE"
agent attacked test 100 5 $here/gemma-4-e4b.jsonl $here/attacks.jsonl
