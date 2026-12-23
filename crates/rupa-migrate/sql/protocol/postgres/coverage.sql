SELECT claim.kind, claim.id, claim.version, claim.checksum, claim.status,
       member.version, member.checksum
FROM {journal} AS member
JOIN {journal} AS claim ON claim.id = member.covered_by
WHERE member.kind = 'covered' AND member.status IS NULL
ORDER BY member.id
