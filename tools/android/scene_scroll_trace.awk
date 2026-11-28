$1 != "tab=2" || $4 != viewport || $2 !~ /^offset=[0-9]+([.][0-9]+)?$/ { bad = 1; next }
{
    offset = substr($2, 8) + 0
    if (NR == 1) {
        if ($3 != "phase=idle" || offset != 0) bad = 1
    } else if ($3 == "phase=drag" && !coasting && !settled) {
        if (offset > drag) drag = offset
    } else if ($3 == "phase=coast" && drag > 0 && !settled) {
        coasting = 1
        if (offset > drag) advanced = 1
    } else if ($3 == "phase=idle" && advanced && offset > drag && !settled) {
        settled = 1
    } else {
        bad = 1
    }
}
END { exit (bad || !settled) }
