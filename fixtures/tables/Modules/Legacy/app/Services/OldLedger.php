<?php

namespace Modules\Legacy\Services;

use Illuminate\Support\Facades\DB;

class OldLedger
{
    public function all(): array
    {
        return DB::table('invoices')->get()->all();
    }
}
