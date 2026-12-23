SELECT claim.kind, claim.id, claim.version, claim.checksum, claim.status,
       member.version, member.checksum
FROM _rupa_migrations AS member
JOIN _rupa_migrations AS claim ON claim.id = member.covered_by
WHERE member.kind = 'covered'
ORDER BY member.id
