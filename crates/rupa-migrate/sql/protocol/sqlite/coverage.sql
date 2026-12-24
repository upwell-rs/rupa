SELECT claim.kind, claim.id, claim.version, claim.checksum, claim.status,
       member.version, member.checksum
FROM main._rupa_migrations AS member
JOIN main._rupa_migrations AS claim ON claim.id = member.covered_by
WHERE member.kind = 'covered' AND member.status IS NULL
ORDER BY member.id
