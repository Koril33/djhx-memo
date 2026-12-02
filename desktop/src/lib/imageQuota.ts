export function imageQuota(used: number, limit: number) {
  if (!Number.isSafeInteger(used) || !Number.isSafeInteger(limit) || used < 0 || limit <= 0)
    return null;
  const mb = (bytes: number) => `${(bytes / 1e6).toFixed(1)} MB`;
  const full = used >= limit;
  return {
    used: !full && mb(used) === mb(limit) ? `< ${mb(limit)}` : mb(used),
    limit: mb(limit),
    full,
    warning: !full && used >= limit - Math.floor(limit / 5),
  };
}
