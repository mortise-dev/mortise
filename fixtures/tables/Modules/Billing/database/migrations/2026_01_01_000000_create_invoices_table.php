<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        Schema::create('invoices', fn ($table) => $table->id());
        Schema::create('payments', fn ($table) => $table->id());
    }
};
