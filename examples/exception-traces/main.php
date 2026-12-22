<?php
// Logs a failure with the calls that led to it, and the causes it wraps.

class ImportError extends RuntimeException {}

class Importer {
    private int $line = 0;

    public function run(array $rows): int {
        $total = 0;
        foreach ($rows as $row) {
            $this->line++;
            $total += $this->amount($row);
        }
        return $total;
    }

    private function amount(string $row, string $separator = ';'): int {
        $cells = explode($separator, $row);
        try {
            return self::number($cells[1] ?? '');
        } catch (InvalidArgumentException $cause) {
            throw new ImportError("Row {$this->line} is invalid", 0, $cause);
        }
    }

    private static function number(string $cell): int {
        if (!is_numeric($cell)) {
            throw new InvalidArgumentException("Not a number: '$cell'");
        }
        return (int) $cell;
    }
}

function report(Throwable $error): void {
    for ($cause = $error; $cause !== null; $cause = $cause->getPrevious()) {
        echo get_class($cause), ': ', $cause->getMessage(), "\n";
        foreach ($cause->getTrace() as $depth => $frame) {
            $name = isset($frame['class']) ? $frame['class'] . $frame['type'] . $frame['function'] : $frame['function'];
            echo '  ', $depth, ' ', $name, '() called on line ', $frame['line'], "\n";
        }
    }
}

echo (new Importer)->run(['apples;12', 'pears;30']), "\n";

try {
    (new Importer)->run(['apples;12', 'a very long product name;many']);
} catch (ImportError $error) {
    report($error);
    echo str_replace(__DIR__ . '/', '', $error->getTraceAsString()), "\n";
}
