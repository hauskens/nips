# Sizes nips keeps its data and renderers within.
{
  # Most elements one nftables set should hold. NixOS checks
  # networking.nftables rulesets at build time with nft under LKL
  # (checkRuleset, on by default), which aborts somewhere between 40k and 45k
  # elements in one interval set; the kernel itself handles millions. Kept
  # under that with headroom: `nftables.sets` warns above it, the `budget`
  # check fails any shipped set above it, and the `nftables-canary` check
  # confirms LKL still accepts a set of exactly this size.
  nftablesSetBudget = 35000;
}
