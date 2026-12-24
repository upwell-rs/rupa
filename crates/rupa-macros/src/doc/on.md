A join condition: `on!(Order::user_id == User::id)`.

```ignore
select::<User>()
    .left_join_on::<Order>(on!(Order::user_id == User::id))
    .filter(on!(Order::total > $min && User::active))
```

The grammar is `#[query(filter = ..)]`'s, with fields written
`Entity::field` (`Entity::field.key` for JSON paths). It expands to a
closure over the join's source handles; each entity must be a source
exactly once. `$name` binds a variable in scope. A leading
`#[rupa(crate = path)]` names the crate root generated code uses, as on
the derives: `on!(#[rupa(crate = rupa::core)] Order::user_id == User::id)`.
