// CPR OpenAI plan aliases and AccountPlanBadge theme tokens.
const aliases = new Map([
  ['team', 'business'], ['self_serve_business_usage_based', 'business'],
  ['self_serve_business_prolite', 'business premium'],
  ['business', 'enterprise'], ['ent26', 'enterprise'], ['hc', 'enterprise'],
  ['enterprise_cbp_usage_based', 'enterprise'], ['enterprise_cbp_automation', 'enterprise (automation)'],
  ['education', 'edu'], ['edu_plus', 'edu plus'], ['edu_pro', 'edu pro'],
  ['sci', 'academic researchers'], ['sci_plus', 'academic researchers plus'],
])
export function planLabel(plan: string | null) {
  const key = plan?.trim().toLowerCase() || ''
  return aliases.get(key) ?? key
}

const fallback = ['blue', 'green', 'cyan', 'orange']
export function planStyle(plan: string | null) {
  const label = planLabel(plan)
  if (!label || label === 'unknown') return
  let color: string
  switch (label) {
    case 'free': case 'go': case 'api': case 'academic researchers': case 'academic researchers plus':
      color = 'cyan'; break
    case 'plus': case 'enterprise': case 'enterprise (automation)':
      color = 'blue'; break
    case 'team': case 'business': case 'business premium':
      color = 'orange'; break
    case 'edu': case 'edu plus': case 'edu pro':
      color = 'green'; break
    case 'prolite': case 'pro': case 'promax':
      color = 'purple'; break
    default: {
      let hash = 0
      for (const c of label) hash += c.codePointAt(0)!
      color = fallback[hash % fallback.length]
    }
  }
  const base = `var(--z-color-${color}-container)`
  const strong = `var(--z-color-${color}-container-strong)`
  return {
    color: `var(--z-color-${color}-on-container)`,
    backgroundColor: label === 'prolite' ? base : label === 'pro' ? `color-mix(in srgb, ${base}, ${strong})` : strong,
  }
}
