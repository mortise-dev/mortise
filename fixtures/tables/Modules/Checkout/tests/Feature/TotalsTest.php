<?php

namespace Modules\Checkout\Tests\Feature;

use Illuminate\Support\Facades\DB;
use Tests\TestCase;

class TotalsTest extends TestCase
{
    public function test_it_sums_the_invoices(): void
    {
        DB::table('invoices')->insert(['total' => 10]);
        $this->assertSame(10.0, DB::table('payments')->sum('total'));
    }
}
