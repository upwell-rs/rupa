# rupa-dsl-std

## Role

The built-in DSL functions (`ilike`, JSON containment, ..), each with a
lowering per dialect and an `eval` for the memory backend.

## Usage

`rupa::dsl::ilike(email, $pattern)` in `#[query(filter = ..)]`, or
`rupa::dsl::ilike(User::EMAIL, "a%")` with the builder.

`lower` and `upper` give back the text type they are given: over a
`VarChar<N>` column they are `VarChar<N>` expressions, so MySQL can index
them; over `String` they stay `String`. Every call reads what its arguments
read: `lower(User::EMAIL)` is an expression over `User`, so
`BTree::on_expr("users_email", lower(User::EMAIL))` infers the entity and a
statement on another entity refuses it at compile time.

## Internal role

Written with `#[rupa::dsl::function]`, like user functions, so it exercises
the same macro.

## Feature flags

None.
