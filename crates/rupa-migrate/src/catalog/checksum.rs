use rupa_core::Dialect;
use sha2::{Digest, Sha256};

use super::identity::Member;
use super::{CHECKSUM_FORMAT, Checksum, ValidationError, encode, normalize};
use crate::{Metadata, MigrationKind, Operation, Plan, Policy, Reversal, VersionScheme};

/// What an artifact's checksum is computed from.
pub(super) struct Artifact<'a> {
    pub(super) stream: &'a str,
    pub(super) scheme: VersionScheme,
    pub(super) metadata: &'static Metadata,
    pub(super) plan: Option<&'a Plan>,
    pub(super) reversal: &'a Reversal,
    pub(super) covers: &'a [Member],
}

/// A computed checksum, and whether it depends on the dialect: its encoding
/// reached a DSL call, or a covered incremental whose checksum does.
pub(super) struct Encoded {
    pub(super) checksum: Checksum,
    pub(super) lowered: bool,
}

/// The artifact checksum. It covers the format, stream, scheme, kind, version
/// and policy, then the body, then any declared inputs. A planned entry's
/// body is its plan, and a SQL file also declares its script as an input. A
/// planned Rust migration declares none, so source refactors that keep its
/// plan keep its checksum. An imperative (scripted) body is opaque and its
/// code is never checksummed: one without declared inputs, as rupa-build
/// generates it, is identified by its metadata alone, so editing its code
/// keeps its checksum. Inputs declared by hand are still hashed. A down
/// body is appended last and only when present, so an irreversible
/// artifact keeps the checksum it had before down bodies existed. A
/// snapshot's coverage manifest follows its inputs. Run-time behaviour,
/// such as what a scripted body reads from its environment, is never
/// covered.
///
/// A DSL call is encoded as its lowering for `target`, and a covered
/// incremental as its checksum for `target`. Without a target nothing is
/// lowered: the result is the artifact's checksum for every dialect unless
/// it is `lowered`, in which case it is meaningless and only says that the
/// artifact needs a checksum per dialect.
pub(super) fn checksum(
    artifact: &Artifact<'_>,
    target: Option<&dyn Dialect>,
) -> Result<Encoded, ValidationError> {
    let Artifact {
        stream,
        scheme,
        metadata,
        plan,
        reversal,
        covers,
    } = *artifact;
    let mut hash = Sha256::new();
    let mut lowered = false;
    let kind = match metadata.kind {
        MigrationKind::Incremental => "incremental",
        MigrationKind::Snapshot => "snapshot",
    };
    let policy = match metadata.policy {
        Policy::TransactionalRequired => "transactional-required",
        Policy::NonTransactional => "nontransactional",
    };
    let empty = |plan: &Plan| plan.parts().next().is_none();

    if plan.is_some_and(empty) || matches!(reversal, Reversal::Planned(down) if empty(down)) {
        return Err(ValidationError::EmptyPlan(metadata.version.into()));
    }

    for field in [
        CHECKSUM_FORMAT,
        stream,
        scheme.as_str(),
        kind,
        metadata.version,
        "sync",
        policy,
    ] {
        hash_field(&mut hash, field.as_bytes());
    }

    match plan {
        Some(plan) => {
            hash_field(&mut hash, b"planned");
            lowered |= hash_plan(&mut hash, plan, target)?;
        }
        None => hash_field(&mut hash, b"imperative"),
    }

    hash_inputs(&mut hash, metadata.inputs)?;

    if metadata.kind == MigrationKind::Snapshot {
        hash_field(&mut hash, b"covers");
        hash_field(&mut hash, &(covers.len() as u64).to_be_bytes());

        for covered in covers {
            hash_field(&mut hash, covered.version.to_string().as_bytes());

            match (covered.identity.fixed(), target) {
                (Some(checksum), _) => hash_field(&mut hash, checksum.as_bytes()),
                (None, Some(target)) => {
                    let checksum = covered.identity.try_checksum_for(target.id())?;

                    hash_field(&mut hash, checksum.as_bytes());
                }
                (None, None) => lowered = true,
            }
        }
    }

    match reversal {
        Reversal::Irreversible => {}
        Reversal::Planned(down) => {
            hash_field(&mut hash, b"down-planned");
            lowered |= hash_plan(&mut hash, down, target)?;
        }
        Reversal::Imperative => hash_field(&mut hash, b"down-imperative"),
    }

    Ok(Encoded {
        checksum: Checksum::from_bytes(hash.finalize().into()),
        lowered,
    })
}

/// Hashes a plan's operation count and each operation, returning whether
/// the encoding reached a DSL call.
fn hash_plan(
    hash: &mut Sha256,
    plan: &Plan,
    target: Option<&dyn Dialect>,
) -> Result<bool, ValidationError> {
    let operations = plan.operations();
    let mut lowered = false;

    hash_field(hash, &(operations.len() as u64).to_be_bytes());

    for operation in operations {
        match operation {
            Operation::Sql(sql) => {
                let sql = normalize(sql, "planned SQL")?;

                hash_field(hash, b"sql");
                hash_field(hash, sql.as_bytes());
            }
            Operation::Schema(op) => {
                hash_field(hash, b"schema");

                let mut encoder = encode::Encoder::new(hash, target);

                encoder.schema(op);
                lowered |= encoder.reached_dsl();
            }
            Operation::Native { engine, sql } => {
                let sql = normalize(sql, "native SQL")?;

                hash_field(hash, b"native");
                hash_field(hash, engine.as_str().as_bytes());
                hash_field(hash, sql.as_bytes());
            }
            Operation::Commit => hash_field(hash, b"commit"),
        }
    }

    Ok(lowered)
}

/// Hashes the declared inputs in path order, rejecting invalid or duplicate paths.
fn hash_inputs(hash: &mut Sha256, inputs: &[crate::ArtifactInput]) -> Result<(), ValidationError> {
    let mut inputs: Vec<_> = inputs.iter().collect();

    hash_field(hash, b"inputs");
    hash_field(hash, &(inputs.len() as u64).to_be_bytes());
    inputs.sort_by_key(|input| input.path);

    for (index, input) in inputs.iter().enumerate() {
        if input.path.is_empty()
            || input.path.contains('\\')
            || input
                .path
                .split('/')
                .any(|c| c.is_empty() || c == "." || c == ".." || c.contains(':'))
            || (index > 0 && inputs[index - 1].path == input.path)
        {
            return Err(ValidationError::InputPath(input.path.into()));
        }

        let contents = normalize(input.contents, input.path)?;

        hash_field(hash, input.path.as_bytes());
        hash_field(hash, contents.as_bytes());
    }

    Ok(())
}

pub(super) fn hash_field(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_be_bytes());
    hash.update(bytes);
}
